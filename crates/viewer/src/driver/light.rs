use std::net::SocketAddr;

use openremote_auth::Fingerprint;
use openremote_proto::wire;
use quinn::Connection;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;

use super::connector::{Connector, Opened};
use super::link::write_messages;
use crate::link::ConnectFailure;

#[derive(Debug)]
pub(crate) enum Signal {
    Opened(Box<Opened>),
    Failed(ConnectFailure),
    Message(Box<wire::server_message::Msg>),
    Closed,
    Version(Option<wire::VersionInfo>),
}

#[derive(Debug)]
pub(crate) struct LightLink {
    connector: Connector,
    address: SocketAddr,
    pin: Option<Fingerprint>,
    signals: UnboundedSender<Signal>,
    inbox: UnboundedReceiver<Signal>,
    connection: Option<Connection>,
    control: Option<UnboundedSender<wire::ClientMessage>>,
    tasks: JoinSet<()>,
}

impl LightLink {
    pub(crate) fn new(connector: Connector, address: SocketAddr, pin: Option<Fingerprint>) -> Self {
        let (signals, inbox) = mpsc::unbounded_channel();
        Self {
            connector,
            address,
            pin,
            signals,
            inbox,
            connection: None,
            control: None,
            tasks: JoinSet::new(),
        }
    }

    pub(crate) async fn next(&mut self) -> Option<Signal> {
        self.inbox.recv().await
    }

    pub(crate) fn connect(&mut self) {
        self.close();
        let connector = self.connector.clone();
        let (address, pin, signals) = (self.address, self.pin, self.signals.clone());
        self.tasks.spawn(async move {
            let signal = match connector.open_control(address, pin).await {
                Ok(opened) => Signal::Opened(Box::new(opened)),
                Err(failure) => Signal::Failed(failure),
            };
            let _ = signals.send(signal);
        });
    }

    pub(crate) fn check_version(&mut self) {
        let connector = self.connector.clone();
        let (address, pin, signals) = (self.address, self.pin, self.signals.clone());
        self.tasks.spawn(async move {
            let _ = signals.send(Signal::Version(connector.version(address, pin).await));
        });
    }

    pub(crate) fn opened(&mut self, opened: Opened) {
        let Opened {
            connection,
            sender,
            mut receiver,
            ..
        } = opened;
        let (control, outbox) = mpsc::unbounded_channel();
        self.tasks.spawn(write_messages(sender, outbox));
        let signals = self.signals.clone();
        let closed = connection.clone();
        self.tasks.spawn(async move {
            while let Ok(Some(message)) = receiver.next::<wire::ServerMessage>().await {
                if let Some(message) = message.msg {
                    let _ = signals.send(Signal::Message(Box::new(message)));
                }
            }
            closed.closed().await;
            let _ = signals.send(Signal::Closed);
        });
        self.connection = Some(connection);
        self.control = Some(control);
    }

    pub(crate) fn send(&self, message: wire::client_message::Msg) {
        if let Some(control) = &self.control {
            let _ = control.send(wire::ClientMessage { msg: Some(message) });
        }
    }

    pub(crate) fn close(&mut self) {
        self.tasks.abort_all();
        self.control = None;
        if let Some(connection) = self.connection.take() {
            connection.close(0_u32.into(), b"");
        }
        let (signals, inbox) = mpsc::unbounded_channel();
        self.signals = signals;
        self.inbox = inbox;
    }
}

impl Drop for LightLink {
    fn drop(&mut self) {
        self.close();
    }
}
