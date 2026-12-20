use std::net::SocketAddr;
use std::sync::Arc;

use openremote_auth::Fingerprint;
use openremote_media::Clock;
use openremote_proto::StateMachine;
use tokio::sync::Semaphore;

use super::connector::Connector;
use super::light::{LightLink, Signal};
use super::sleep_until;
use crate::link::ViewerInfo;
use crate::probe::{Probe, ProbeAction, ProbeEvent, ProbeOutcome};

const CONCURRENT_PROBES: usize = 8;

#[derive(Debug, Clone)]
pub struct Prober {
    connector: Connector,
    viewer: ViewerInfo,
    permits: Arc<Semaphore>,
    clock: Clock,
}

impl Prober {
    pub fn new(connector: Connector, viewer: ViewerInfo, clock: Clock) -> Self {
        Self {
            connector,
            viewer,
            permits: Arc::new(Semaphore::new(CONCURRENT_PROBES)),
            clock,
        }
    }

    pub async fn probe(
        &self,
        address: SocketAddr,
        pin: Option<Fingerprint>,
        directory: bool,
    ) -> ProbeOutcome {
        let Ok(_permit) = self.permits.acquire().await else {
            return ProbeOutcome::Unreachable;
        };
        let mut link = LightLink::new(self.connector.clone(), address, pin);
        let mut machine = Probe::new(self.viewer.clone(), directory);
        let mut actions = Vec::new();
        machine.handle(self.clock.now_us(), ProbeEvent::Start, &mut actions);
        loop {
            for action in actions.drain(..) {
                match action {
                    ProbeAction::Connect => link.connect(),
                    ProbeAction::Send(message) => link.send(message),
                    ProbeAction::Close => link.close(),
                    ProbeAction::CheckVersion => link.check_version(),
                    ProbeAction::Done(outcome) => return outcome,
                }
            }
            let deadline = machine.next_deadline();
            let event = tokio::select! {
                Some(signal) = link.next() => match signal {
                    Signal::Opened(opened) => {
                        let fingerprint = opened.fingerprint;
                        link.opened(*opened);
                        ProbeEvent::Connected(fingerprint)
                    }
                    Signal::Failed(failure) => ProbeEvent::ConnectFailed(failure),
                    Signal::Message(message) => ProbeEvent::Message(message),
                    Signal::Version(info) => ProbeEvent::VersionChecked(info),
                    Signal::Closed => continue,
                },
                () = sleep_until(&self.clock, deadline) => ProbeEvent::Timer,
            };
            machine.handle(self.clock.now_us(), event, &mut actions);
        }
    }
}
