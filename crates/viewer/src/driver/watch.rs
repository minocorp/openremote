use std::net::SocketAddr;

use openremote_auth::Fingerprint;
use openremote_media::Clock;
use openremote_proto::StateMachine;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::connector::Connector;
use super::light::{LightLink, Signal};
use super::sleep_until;
use crate::link::ViewerInfo;
use crate::watch::{Watch, WatchAction, WatchEvent, WatchUpdate};

#[derive(Debug)]
pub struct WatchHandle {
    events: UnboundedSender<WatchEvent>,
}

impl WatchHandle {
    pub fn spawn(
        connector: Connector,
        address: SocketAddr,
        pin: Option<Fingerprint>,
        viewer: ViewerInfo,
        clock: Clock,
    ) -> (Self, UnboundedReceiver<WatchUpdate>) {
        let (events, inbox) = mpsc::unbounded_channel();
        let (updates, outbox) = mpsc::unbounded_channel();
        let link = LightLink::new(connector, address, pin);
        tokio::spawn(run(Watch::new(viewer), link, inbox, updates, clock));
        let _ = events.send(WatchEvent::Start);
        (Self { events }, outbox)
    }

    pub fn home_hidden(&self) {
        let _ = self.events.send(WatchEvent::HomeHidden);
    }

    pub fn home_shown(&self) {
        let _ = self.events.send(WatchEvent::HomeShown);
    }

    pub fn request_directory(&self) {
        let _ = self.events.send(WatchEvent::RequestDirectory);
    }
}

async fn run(
    mut machine: Watch,
    mut link: LightLink,
    mut inbox: UnboundedReceiver<WatchEvent>,
    updates: UnboundedSender<WatchUpdate>,
    clock: Clock,
) {
    let mut actions = Vec::new();
    loop {
        let deadline = machine.next_deadline();
        let event = tokio::select! {
            event = inbox.recv() => {
                let Some(event) = event else {
                    break;
                };
                event
            }
            Some(signal) = link.next() => match signal {
                Signal::Opened(opened) => {
                    link.opened(*opened);
                    WatchEvent::Connected
                }
                Signal::Failed(failure) => WatchEvent::ConnectFailed(failure),
                Signal::Message(message) => WatchEvent::Message(message),
                Signal::Closed => WatchEvent::Disconnected,
                Signal::Version(_) => continue,
            },
            () = sleep_until(&clock, deadline) => WatchEvent::Timer,
        };
        machine.handle(clock.now_us(), event, &mut actions);
        for action in actions.drain(..) {
            match action {
                WatchAction::Connect => link.connect(),
                WatchAction::Send(message) => link.send(message),
                WatchAction::Close => link.close(),
                WatchAction::Update(update) => {
                    let _ = updates.send(update);
                }
            }
        }
    }
}
