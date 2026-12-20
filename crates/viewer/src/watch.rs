use openremote_proto::{StateMachine, wire};

use crate::link::{ConnectFailure, ViewerInfo};
use crate::probe::DIRECTORY_WAIT_US;
use crate::problem::{self, Problem, Rejection, unexpected};

const HIDDEN_LINGER_US: u64 = 30_000_000;

#[derive(Debug, Clone, PartialEq)]
pub enum WatchUpdate {
    Welcome(Box<wire::Welcome>),
    Presence(wire::Presence),
    Directory(Option<wire::Directory>),
    Rejected(Problem),
    Closed,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WatchEvent {
    Start,
    Connected,
    ConnectFailed(ConnectFailure),
    Disconnected,
    Message(Box<wire::server_message::Msg>),
    HomeHidden,
    HomeShown,
    RequestDirectory,
    Timer,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WatchAction {
    Connect,
    Send(wire::client_message::Msg),
    Close,
    Update(WatchUpdate),
}

#[derive(Debug)]
pub(crate) struct Watch {
    viewer: ViewerInfo,
    welcomed: bool,
    directory_due: Option<u64>,
    close_at: Option<u64>,
    closed: bool,
}

impl Watch {
    pub(crate) fn new(viewer: ViewerInfo) -> Self {
        Self {
            viewer,
            welcomed: false,
            directory_due: None,
            close_at: None,
            closed: false,
        }
    }

    fn close(&mut self, update: WatchUpdate, out: &mut Vec<WatchAction>) {
        self.closed = true;
        self.close_at = None;
        self.directory_due = None;
        out.push(WatchAction::Close);
        out.push(WatchAction::Update(update));
    }
}

impl Watch {
    fn message(&mut self, message: wire::server_message::Msg, out: &mut Vec<WatchAction>) {
        match message {
            wire::server_message::Msg::Welcome(welcome) => {
                self.welcomed = true;
                out.push(WatchAction::Update(WatchUpdate::Welcome(Box::new(welcome))));
            }
            wire::server_message::Msg::Directory(directory) => {
                if self.directory_due.take().is_some() {
                    out.push(WatchAction::Update(WatchUpdate::Directory(Some(directory))));
                }
            }
            wire::server_message::Msg::Presence(presence) => {
                out.push(WatchAction::Update(WatchUpdate::Presence(presence)));
            }
            wire::server_message::Msg::Reject(reject) => {
                let problem = match problem::rejection(reject.reason) {
                    Rejection::RateLimited => unexpected("rate-limited"),
                    Rejection::Problem(problem) => problem,
                };
                self.close(WatchUpdate::Rejected(problem), out);
            }
            _ => {}
        }
    }

    fn request_directory(&mut self, now_us: u64, out: &mut Vec<WatchAction>) {
        if self.directory_due.is_some() {
            return;
        }
        if self.welcomed {
            self.directory_due = Some(now_us + DIRECTORY_WAIT_US);
            out.push(WatchAction::Send(wire::client_message::Msg::DirectoryRequest(
                wire::DirectoryRequest::default(),
            )));
        } else {
            out.push(WatchAction::Update(WatchUpdate::Directory(None)));
        }
    }
}

impl StateMachine for Watch {
    type Event = WatchEvent;
    type Action = WatchAction;

    fn handle(&mut self, now_us: u64, event: WatchEvent, out: &mut Vec<WatchAction>) {
        if self.closed {
            return;
        }
        match event {
            WatchEvent::Start => out.push(WatchAction::Connect),
            WatchEvent::Connected => out.push(WatchAction::Send(wire::client_message::Msg::Hello(
                self.viewer.hello(wire::Purpose::Watch),
            ))),
            WatchEvent::ConnectFailed(ConnectFailure::PinRejected) => {
                self.close(WatchUpdate::Rejected(Problem::HostKeyChanged), out);
            }
            WatchEvent::ConnectFailed(_) | WatchEvent::Disconnected => self.close(WatchUpdate::Closed, out),
            WatchEvent::Message(message) => self.message(*message, out),
            WatchEvent::HomeHidden => self.close_at = Some(now_us + HIDDEN_LINGER_US),
            WatchEvent::HomeShown => self.close_at = None,
            WatchEvent::RequestDirectory => self.request_directory(now_us, out),
            WatchEvent::Timer => {
                if self.close_at.is_some_and(|at| at <= now_us) {
                    self.close(WatchUpdate::Closed, out);
                } else if self.directory_due.is_some_and(|at| at <= now_us) {
                    self.directory_due = None;
                    out.push(WatchAction::Update(WatchUpdate::Directory(None)));
                }
            }
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        [self.close_at, self.directory_due].into_iter().flatten().min()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use openremote_testkit::{FakeClock, Harness};

    use super::*;
    use crate::link::fixtures::viewer;

    type Server = wire::server_message::Msg;

    fn message(message: Server) -> WatchEvent {
        WatchEvent::Message(Box::new(message))
    }

    fn harness() -> Harness<Watch> {
        let mut harness = Harness::new(Watch::new(viewer(false)), FakeClock::starting_at(0), |_| {
            WatchEvent::Timer
        });
        assert_eq!(harness.feed(WatchEvent::Start), [WatchAction::Connect]);
        harness
    }

    #[test]
    fn watching_says_hello_with_the_watch_purpose_and_forwards_presence() {
        let mut harness = harness();
        let actions = harness.feed(WatchEvent::Connected);
        assert!(matches!(
            &actions[..],
            [WatchAction::Send(wire::client_message::Msg::Hello(hello))] if hello.purpose == wire::Purpose::Watch as i32
        ));
        let welcome = wire::Welcome::default();
        assert_eq!(
            harness.feed(message(Server::Welcome(welcome.clone()))),
            [WatchAction::Update(WatchUpdate::Welcome(Box::new(welcome)))]
        );
        let presence = wire::Presence {
            input_seq: 4,
            ..wire::Presence::default()
        };
        assert_eq!(
            harness.feed(message(Server::Presence(presence.clone()))),
            [WatchAction::Update(WatchUpdate::Presence(presence))]
        );
    }

    #[test]
    fn hiding_the_home_screen_closes_the_watch_after_thirty_seconds() {
        let mut harness = harness();
        harness.feed(WatchEvent::Connected);
        harness.feed(WatchEvent::HomeHidden);
        assert_eq!(harness.advance(Duration::from_millis(29_999)), []);
        assert_eq!(
            harness.advance(Duration::from_millis(1)),
            [
                (30_000_000, WatchAction::Close),
                (30_000_000, WatchAction::Update(WatchUpdate::Closed))
            ]
        );
    }

    #[test]
    fn showing_the_home_screen_again_keeps_watching() {
        let mut harness = harness();
        harness.feed(WatchEvent::HomeHidden);
        harness.advance(Duration::from_secs(10));
        harness.feed(WatchEvent::HomeShown);
        assert_eq!(harness.advance(Duration::from_secs(60)), []);
    }

    fn directory() -> wire::Directory {
        wire::Directory {
            entries: vec![wire::DirectoryEntry {
                stable_node_id: "nGamingPC".into(),
                name: "Gaming PC".into(),
                ..wire::DirectoryEntry::default()
            }],
        }
    }

    fn welcomed() -> Harness<Watch> {
        let mut harness = harness();
        harness.feed(WatchEvent::Connected);
        harness.feed(message(Server::Welcome(wire::Welcome::default())));
        harness
    }

    #[test]
    fn a_welcomed_watch_carries_one_directory_request_and_forwards_its_answer() {
        let mut harness = welcomed();
        assert_eq!(
            harness.feed(WatchEvent::RequestDirectory),
            [WatchAction::Send(wire::client_message::Msg::DirectoryRequest(
                wire::DirectoryRequest::default()
            ))]
        );
        assert_eq!(harness.feed(WatchEvent::RequestDirectory), []);
        assert_eq!(
            harness.feed(message(Server::Directory(directory()))),
            [WatchAction::Update(WatchUpdate::Directory(Some(directory())))]
        );
        assert_eq!(harness.feed(message(Server::Directory(directory()))), []);
        assert_eq!(harness.advance(Duration::from_secs(1)), []);
    }

    #[test]
    fn an_unanswered_directory_request_comes_back_empty_after_800_ms() {
        let mut harness = welcomed();
        harness.feed(WatchEvent::RequestDirectory);
        assert_eq!(harness.advance(Duration::from_millis(799)), []);
        assert_eq!(
            harness.advance(Duration::from_millis(1)),
            [(800_000, WatchAction::Update(WatchUpdate::Directory(None)))]
        );
        assert_eq!(harness.feed(message(Server::Directory(directory()))), []);
    }

    #[test]
    fn a_directory_request_before_the_welcome_comes_back_empty_at_once() {
        let mut harness = harness();
        harness.feed(WatchEvent::Connected);
        assert_eq!(
            harness.feed(WatchEvent::RequestDirectory),
            [WatchAction::Update(WatchUpdate::Directory(None))]
        );
    }

    #[test]
    fn closing_the_watch_drops_a_pending_directory_request() {
        let mut harness = welcomed();
        harness.feed(WatchEvent::RequestDirectory);
        assert_eq!(
            harness.feed(WatchEvent::Disconnected),
            [WatchAction::Close, WatchAction::Update(WatchUpdate::Closed)]
        );
        assert_eq!(harness.advance(Duration::from_secs(1)), []);
    }

    #[test]
    fn a_lost_or_rejected_watch_closes_once() {
        let mut harness = harness();
        let reject = Server::Reject(wire::Reject {
            reason: wire::RejectReason::NotAllowed as i32,
        });
        assert_eq!(
            harness.feed(message(reject)),
            [
                WatchAction::Close,
                WatchAction::Update(WatchUpdate::Rejected(Problem::NotAllowed))
            ]
        );
        assert_eq!(harness.feed(WatchEvent::Disconnected), []);
    }
}
