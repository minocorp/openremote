use std::sync::mpsc::SyncSender;

use openremote_media::{ClipboardData, ClipboardFormat};
use openremote_proto::datagram::{HostDatagram, ViewerDatagram};
use openremote_proto::{Message, wire};
use openremote_transport::{Channel, MessageReceiver, MessageSender, accept_bi, accept_uni, open_uni};
use quinn::Connection;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;

use super::connector::Opened;
use crate::session::{LinkId, SessionEvent};

#[derive(Debug, Clone, Copy)]
pub(crate) enum HostRequest {
    Clipboard(wire::ClipboardRequest),
    File(wire::FileRequest),
}

#[derive(Debug)]
pub(crate) enum Internal {
    Event(Box<SessionEvent>),
    Opened {
        link: LinkId,
        opened: Box<Opened>,
    },
    Requested {
        sender: MessageSender,
        request: HostRequest,
    },
    PasteWanted {
        format: ClipboardFormat,
        reply: SyncSender<Option<ClipboardData>>,
    },
}

impl Internal {
    pub(crate) fn event(event: SessionEvent) -> Self {
        Self::Event(Box::new(event))
    }
}

#[derive(Debug)]
pub(crate) struct LinkIo {
    connection: Connection,
    control: UnboundedSender<wire::ClientMessage>,
    input: Option<UnboundedSender<wire::InputEvent>>,
    tasks: JoinSet<()>,
}

impl LinkIo {
    pub(crate) fn start(link: LinkId, opened: Opened, internal: &UnboundedSender<Internal>) -> Self {
        let Opened {
            connection,
            sender,
            receiver,
            ..
        } = opened;
        let mut tasks = JoinSet::new();
        let (control, outbox) = mpsc::unbounded_channel();
        tasks.spawn(write_messages(sender, outbox));
        tasks.spawn(read_control(link, receiver, internal.clone()));
        tasks.spawn(accept_unidirectional(link, connection.clone(), internal.clone()));
        tasks.spawn(accept_bidirectional(connection.clone(), internal.clone()));
        tasks.spawn(read_datagrams(link, connection.clone(), internal.clone()));
        tasks.spawn(watch_closed(link, connection.clone(), internal.clone()));
        Self {
            connection,
            control,
            input: None,
            tasks,
        }
    }

    pub(crate) fn connection(&self) -> &Connection {
        &self.connection
    }

    pub(crate) fn send(&self, message: wire::client_message::Msg) {
        let _ = self.control.send(wire::ClientMessage { msg: Some(message) });
    }

    pub(crate) fn open_input(&mut self) {
        let (input, outbox) = mpsc::unbounded_channel();
        let connection = self.connection.clone();
        self.tasks.spawn(async move {
            if let Ok(sender) = open_uni(&connection, Channel::Input).await {
                write_messages(sender, outbox).await;
            }
        });
        self.input = Some(input);
    }

    pub(crate) fn send_input(&self, event: wire::InputEvent) {
        if let Some(input) = &self.input {
            let _ = input.send(event);
        }
    }

    pub(crate) fn send_datagram(&self, datagram: &ViewerDatagram) {
        let _ = self.connection.send_datagram(datagram.encode());
    }

    pub(crate) fn srtt_us(&self) -> u64 {
        u64::try_from(self.connection.rtt().as_micros()).unwrap_or(u64::MAX)
    }
}

impl Drop for LinkIo {
    fn drop(&mut self) {
        self.connection.close(0_u32.into(), b"");
    }
}

pub(crate) async fn write_messages<M: Message>(mut sender: MessageSender, mut outbox: UnboundedReceiver<M>) {
    while let Some(message) = outbox.recv().await {
        if sender.send(&message).await.is_err() {
            return;
        }
    }
}

fn deliver(internal: &UnboundedSender<Internal>, event: SessionEvent) {
    let _ = internal.send(Internal::event(event));
}

async fn read_control(link: LinkId, mut receiver: MessageReceiver, internal: UnboundedSender<Internal>) {
    while let Ok(Some(message)) = receiver.next::<wire::ServerMessage>().await {
        if let Some(message) = message.msg {
            deliver(&internal, SessionEvent::Control { link, message });
        }
    }
}

async fn accept_unidirectional(link: LinkId, connection: Connection, internal: UnboundedSender<Internal>) {
    let mut readers = JoinSet::new();
    while connection.close_reason().is_none() {
        while readers.try_join_next().is_some() {}
        match accept_uni(&connection).await {
            Ok((Channel::Events, receiver)) => {
                readers.spawn(read_events(link, receiver, internal.clone()));
            }
            Ok((Channel::Refine, receiver)) => {
                readers.spawn(read_refine(link, receiver, internal.clone()));
            }
            Ok(_) | Err(_) => {}
        }
    }
}

async fn read_events(link: LinkId, mut receiver: MessageReceiver, internal: UnboundedSender<Internal>) {
    while let Ok(Some(event)) = receiver.next::<wire::HostEvent>().await {
        if let Some(event) = event.event {
            deliver(&internal, SessionEvent::HostEvent { link, event });
        }
    }
}

async fn read_refine(link: LinkId, mut receiver: MessageReceiver, internal: UnboundedSender<Internal>) {
    let Ok(Some(header)) = receiver.next::<wire::RefineHeader>().await else {
        return;
    };
    while let Ok(Some(tile)) = receiver.next::<wire::RefineTile>().await {
        deliver(
            &internal,
            SessionEvent::Refine {
                link,
                epoch: header.epoch,
                frame: header.frame,
                tile,
            },
        );
    }
}

async fn accept_bidirectional(connection: Connection, internal: UnboundedSender<Internal>) {
    let mut readers = JoinSet::new();
    while connection.close_reason().is_none() {
        while readers.try_join_next().is_some() {}
        if let Ok((channel, sender, receiver)) = accept_bi(&connection).await {
            readers.spawn(read_request(channel, sender, receiver, internal.clone()));
        }
    }
}

async fn read_request(
    channel: Channel,
    sender: MessageSender,
    mut receiver: MessageReceiver,
    internal: UnboundedSender<Internal>,
) {
    let request = match channel {
        Channel::Clipboard => receiver.next().await.ok().flatten().map(HostRequest::Clipboard),
        Channel::File => receiver.next().await.ok().flatten().map(HostRequest::File),
        Channel::Control | Channel::Input | Channel::Events | Channel::Refine => None,
    };
    if let Some(request) = request {
        let _ = internal.send(Internal::Requested { sender, request });
    }
}

async fn read_datagrams(link: LinkId, connection: Connection, internal: UnboundedSender<Internal>) {
    while let Ok(bytes) = connection.read_datagram().await {
        if let Ok(datagram) = HostDatagram::parse(bytes) {
            deliver(&internal, SessionEvent::Datagram { link, datagram });
        }
    }
}

async fn watch_closed(link: LinkId, connection: Connection, internal: UnboundedSender<Internal>) {
    connection.closed().await;
    deliver(&internal, SessionEvent::Disconnected { link });
}
