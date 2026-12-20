use openremote_auth::Fingerprint;
use openremote_proto::{StateMachine, wire};

use crate::link::{ConnectFailure, ViewerInfo};
use crate::problem::{self, Problem, Rejection, unexpected};
use crate::version::outdated_side;

const ATTEMPT_US: u64 = 800_000;
pub(crate) const DIRECTORY_WAIT_US: u64 = 800_000;
const RATE_LIMIT_RETRY_US: u64 = 1_000_000;
const RATE_LIMIT_RETRIES: u32 = 3;

#[derive(Debug, Clone, PartialEq)]
pub enum ProbeOutcome {
    Found {
        welcome: Box<wire::Welcome>,
        directory: Option<wire::Directory>,
        fingerprint: Option<Fingerprint>,
    },
    Rejected(Problem),
    Unreachable,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ProbeEvent {
    Start,
    Connected(Option<Fingerprint>),
    ConnectFailed(ConnectFailure),
    Message(Box<wire::server_message::Msg>),
    VersionChecked(Option<wire::VersionInfo>),
    Timer,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ProbeAction {
    Connect,
    Send(wire::client_message::Msg),
    Close,
    CheckVersion,
    Done(ProbeOutcome),
}

#[derive(Debug)]
pub(crate) struct Probe {
    viewer: ViewerInfo,
    directory: bool,
    deadline: Option<u64>,
    retry_at: Option<u64>,
    rate_limited: u32,
    fingerprint: Option<Fingerprint>,
    welcome: Option<Box<wire::Welcome>>,
    done: bool,
}

impl ProbeEvent {
    #[cfg(test)]
    fn message(message: wire::server_message::Msg) -> Self {
        Self::Message(Box::new(message))
    }
}

impl Probe {
    pub(crate) fn new(viewer: ViewerInfo, directory: bool) -> Self {
        Self {
            viewer,
            directory,
            deadline: None,
            retry_at: None,
            rate_limited: 0,
            fingerprint: None,
            welcome: None,
            done: false,
        }
    }

    fn finish(&mut self, outcome: ProbeOutcome, out: &mut Vec<ProbeAction>) {
        self.done = true;
        self.deadline = None;
        self.retry_at = None;
        out.push(ProbeAction::Close);
        out.push(ProbeAction::Done(outcome));
    }

    fn attempt(&mut self, now_us: u64, out: &mut Vec<ProbeAction>) {
        self.deadline = Some(now_us + ATTEMPT_US);
        out.push(ProbeAction::Connect);
    }

    fn found(&mut self, directory: Option<wire::Directory>, out: &mut Vec<ProbeAction>) {
        if let Some(welcome) = self.welcome.take() {
            let fingerprint = self.fingerprint;
            self.finish(
                ProbeOutcome::Found {
                    welcome,
                    directory,
                    fingerprint,
                },
                out,
            );
        }
    }

    fn message(&mut self, now_us: u64, message: wire::server_message::Msg, out: &mut Vec<ProbeAction>) {
        use wire::server_message::Msg;
        match message {
            Msg::Welcome(welcome) => {
                self.welcome = Some(Box::new(welcome));
                if self.directory {
                    self.deadline = Some(now_us + DIRECTORY_WAIT_US);
                    out.push(ProbeAction::Send(wire::client_message::Msg::DirectoryRequest(
                        wire::DirectoryRequest::default(),
                    )));
                } else {
                    self.found(None, out);
                }
            }
            Msg::Directory(directory) => self.found(Some(directory), out),
            Msg::Reject(reject) => match problem::rejection(reject.reason) {
                Rejection::RateLimited if self.rate_limited < RATE_LIMIT_RETRIES => {
                    self.rate_limited += 1;
                    self.deadline = None;
                    self.retry_at = Some(now_us + RATE_LIMIT_RETRY_US);
                    out.push(ProbeAction::Close);
                }
                Rejection::RateLimited => {
                    self.finish(ProbeOutcome::Rejected(unexpected("rate-limited")), out);
                }
                Rejection::Problem(problem) => self.finish(ProbeOutcome::Rejected(problem), out),
            },
            _ => {}
        }
    }
}

impl StateMachine for Probe {
    type Event = ProbeEvent;
    type Action = ProbeAction;

    fn handle(&mut self, now_us: u64, event: ProbeEvent, out: &mut Vec<ProbeAction>) {
        if self.done {
            return;
        }
        match event {
            ProbeEvent::Start => self.attempt(now_us, out),
            ProbeEvent::Connected(fingerprint) => {
                self.fingerprint = fingerprint;
                out.push(ProbeAction::Send(wire::client_message::Msg::Hello(
                    self.viewer.hello(wire::Purpose::Probe),
                )));
            }
            ProbeEvent::ConnectFailed(ConnectFailure::AlpnMismatch) => {
                self.deadline = None;
                out.push(ProbeAction::CheckVersion);
            }
            ProbeEvent::ConnectFailed(ConnectFailure::PinRejected) => {
                self.finish(ProbeOutcome::Rejected(Problem::HostKeyChanged), out);
            }
            ProbeEvent::ConnectFailed(ConnectFailure::TimedOut) => {
                self.finish(ProbeOutcome::Unreachable, out);
            }
            ProbeEvent::ConnectFailed(ConnectFailure::Other(id)) => {
                self.finish(ProbeOutcome::Rejected(unexpected(&id)), out);
            }
            ProbeEvent::Message(message) => self.message(now_us, *message, out),
            ProbeEvent::VersionChecked(info) => {
                let problem = info.map_or_else(
                    || unexpected("version-info"),
                    |info| Problem::UpdateRequired(outdated_side(&info, &self.viewer.app_version)),
                );
                self.finish(ProbeOutcome::Rejected(problem), out);
            }
            ProbeEvent::Timer => {
                if self.retry_at.is_some_and(|at| at <= now_us) {
                    self.retry_at = None;
                    self.attempt(now_us, out);
                } else if self.deadline.is_some_and(|at| at <= now_us) {
                    if self.welcome.is_some() {
                        self.found(None, out);
                    } else {
                        self.finish(ProbeOutcome::Unreachable, out);
                    }
                }
            }
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        self.retry_at.or(self.deadline)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use openremote_testkit::{FakeClock, Harness};

    use super::*;
    use crate::link::fixtures::viewer;
    use crate::problem::Side;

    type Server = wire::server_message::Msg;

    fn harness(directory: bool) -> Harness<Probe> {
        Harness::new(
            Probe::new(viewer(false), directory),
            FakeClock::starting_at(0),
            |_| ProbeEvent::Timer,
        )
    }

    fn welcome() -> wire::Welcome {
        wire::Welcome {
            host_name: "Mac mini".into(),
            ..wire::Welcome::default()
        }
    }

    fn outcome(actions: &[ProbeAction]) -> Option<&ProbeOutcome> {
        actions.iter().find_map(|action| match action {
            ProbeAction::Done(outcome) => Some(outcome),
            _ => None,
        })
    }

    #[test]
    fn a_probe_says_hello_with_the_probe_purpose_and_reports_the_welcome_with_the_key_it_saw() {
        let mut harness = harness(false);
        assert_eq!(harness.feed(ProbeEvent::Start), [ProbeAction::Connect]);
        let key = Fingerprint([4; 32]);
        let actions = harness.feed(ProbeEvent::Connected(Some(key)));
        assert!(matches!(
            &actions[..],
            [ProbeAction::Send(wire::client_message::Msg::Hello(hello))] if hello.purpose == wire::Purpose::Probe as i32
        ));
        let actions = harness.feed(ProbeEvent::message(Server::Welcome(welcome())));
        assert_eq!(actions[0], ProbeAction::Close);
        assert_eq!(
            outcome(&actions),
            Some(&ProbeOutcome::Found {
                welcome: Box::new(welcome()),
                directory: None,
                fingerprint: Some(key)
            })
        );
    }

    #[test]
    fn a_host_that_does_not_answer_within_800_ms_is_unreachable() {
        let mut harness = harness(false);
        harness.feed(ProbeEvent::Start);
        harness.feed(ProbeEvent::Connected(None));
        assert_eq!(harness.advance(Duration::from_millis(799)), []);
        let fired = harness.advance(Duration::from_millis(1));
        assert_eq!(
            fired,
            [
                (800_000, ProbeAction::Close),
                (800_000, ProbeAction::Done(ProbeOutcome::Unreachable))
            ]
        );
    }

    #[test]
    fn asking_for_the_directory_waits_another_800_ms_for_it() {
        let mut harness = harness(true);
        harness.feed(ProbeEvent::Start);
        harness.feed(ProbeEvent::Connected(None));
        harness.advance(Duration::from_millis(500));
        let actions = harness.feed(ProbeEvent::message(Server::Welcome(welcome())));
        assert!(matches!(
            &actions[..],
            [ProbeAction::Send(wire::client_message::Msg::DirectoryRequest(_))]
        ));
        let directory = wire::Directory::default();
        let actions = harness.feed(ProbeEvent::message(Server::Directory(directory.clone())));
        assert_eq!(
            outcome(&actions),
            Some(&ProbeOutcome::Found {
                welcome: Box::new(welcome()),
                directory: Some(directory),
                fingerprint: None
            })
        );
    }

    #[test]
    fn a_missing_directory_still_reports_the_welcome() {
        let mut harness = harness(true);
        harness.feed(ProbeEvent::Start);
        harness.feed(ProbeEvent::Connected(None));
        harness.feed(ProbeEvent::message(Server::Welcome(welcome())));
        let fired: Vec<ProbeAction> = harness
            .advance(Duration::from_millis(800))
            .into_iter()
            .map(|(_, action)| action)
            .collect();
        assert_eq!(
            outcome(&fired),
            Some(&ProbeOutcome::Found {
                welcome: Box::new(welcome()),
                directory: None,
                fingerprint: None
            })
        );
    }

    #[test]
    fn a_rate_limited_probe_retries_three_times_one_second_apart() {
        let mut harness = harness(false);
        harness.feed(ProbeEvent::Start);
        let limited = || {
            ProbeEvent::message(Server::Reject(wire::Reject {
                reason: wire::RejectReason::RateLimited as i32,
            }))
        };
        for attempt in 1..=3_u64 {
            harness.feed(ProbeEvent::Connected(None));
            assert_eq!(harness.feed(limited()), [ProbeAction::Close]);
            let fired = harness.advance(Duration::from_secs(1));
            assert_eq!(fired, [(attempt * 1_000_000, ProbeAction::Connect)]);
        }
        harness.feed(ProbeEvent::Connected(None));
        assert_eq!(
            outcome(&harness.feed(limited())),
            Some(&ProbeOutcome::Rejected(Problem::Unexpected(
                "rate-limited".into()
            )))
        );
    }

    #[test]
    fn rejections_pin_mismatches_and_version_gaps_are_classified() {
        let mut rejected = harness(false);
        rejected.feed(ProbeEvent::Start);
        let actions = rejected.feed(ProbeEvent::message(Server::Reject(wire::Reject {
            reason: wire::RejectReason::NotAllowed as i32,
        })));
        assert_eq!(
            outcome(&actions),
            Some(&ProbeOutcome::Rejected(Problem::NotAllowed))
        );

        let mut pinned = harness(false);
        pinned.feed(ProbeEvent::Start);
        let actions = pinned.feed(ProbeEvent::ConnectFailed(ConnectFailure::PinRejected));
        assert_eq!(
            outcome(&actions),
            Some(&ProbeOutcome::Rejected(Problem::HostKeyChanged))
        );

        let mut versioned = harness(false);
        versioned.feed(ProbeEvent::Start);
        let actions = versioned.feed(ProbeEvent::ConnectFailed(ConnectFailure::AlpnMismatch));
        assert_eq!(actions, [ProbeAction::CheckVersion]);
        let info = wire::VersionInfo {
            app_version: "2.0.0".into(),
            majors: vec![2],
        };
        let actions = versioned.feed(ProbeEvent::VersionChecked(Some(info)));
        assert_eq!(
            outcome(&actions),
            Some(&ProbeOutcome::Rejected(Problem::UpdateRequired(Side::Viewer)))
        );
    }
}
