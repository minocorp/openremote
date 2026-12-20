use std::sync::Arc;
use std::time::Duration;

use openremote_proto::datagram::ViewerDatagram;
use openremote_proto::frame;
use openremote_proto::wire::{ClientMessage, InputEvent, ServerMessage, VersionInfo};
use openremote_transport::{
    ACCEPTED_MAJORS, Alpn, Channel, MessageReceiver, MessageSender, accept_bi, accept_uni, handshake,
    negotiated_alpn,
};
use quinn::{Connection, Endpoint};
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinHandle, JoinSet};

use super::transfer::{serve_clipboard, serve_file};
use super::{Inbound, Shared};
use crate::input::InputSignal;
use crate::machine::{ConnId, HostSignal};
use crate::media::MediaSignal;

const FLUSH: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub(super) enum Outgoing {
    Message(Box<ServerMessage>),
    Close,
}

pub(super) fn accept_loop(endpoint: Endpoint, shared: Arc<Shared>, app_version: String) -> JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(incoming) = endpoint.accept().await {
            let shared = shared.clone();
            let app_version = app_version.clone();
            tokio::spawn(async move {
                let Ok(connecting) = incoming.accept() else {
                    return;
                };
                let Ok(connection) = handshake(connecting).await else {
                    return;
                };
                if negotiated_alpn(&connection) == Some(Alpn::Version) {
                    send_version(&connection, app_version).await;
                } else {
                    let _ = shared.inbound.send(Inbound::Connected(connection));
                }
            });
        }
    })
}

async fn send_version(connection: &Connection, app_version: String) {
    let info = VersionInfo {
        app_version,
        majors: ACCEPTED_MAJORS.to_vec(),
    };
    if let (Ok(mut stream), Ok(bytes)) = (connection.open_uni().await, frame::encode(&info))
        && stream.write_all(&bytes).await.is_ok()
        && stream.finish().is_ok()
    {
        let _ = tokio::time::timeout(FLUSH, stream.stopped()).await;
    }
    connection.close(0_u32.into(), b"");
}

pub(super) fn spawn_connection(
    id: ConnId,
    connection: Connection,
    shared: Arc<Shared>,
) -> mpsc::UnboundedSender<Outgoing> {
    let (outbox, received) = mpsc::unbounded_channel();
    tokio::spawn(run(id, connection, received, shared));
    outbox
}

async fn run(
    id: ConnId,
    connection: Connection,
    mut outbox: mpsc::UnboundedReceiver<Outgoing>,
    shared: Arc<Shared>,
) {
    let (control_tx, mut control_rx) = oneshot::channel();
    let mut tasks = JoinSet::new();
    tasks.spawn(bidirectional(id, connection.clone(), shared.clone(), control_tx));
    tasks.spawn(unidirectional(id, connection.clone(), shared.clone()));
    tasks.spawn(datagrams(id, connection.clone(), shared.clone()));
    let mut waiting = true;
    let mut control: Option<MessageSender> = None;
    loop {
        tokio::select! {
            biased;
            sender = &mut control_rx, if waiting => {
                waiting = false;
                control = sender.ok();
            }
            outgoing = outbox.recv() => match outgoing {
                Some(Outgoing::Message(message)) => {
                    if let Some(sender) = control.as_mut()
                        && sender.send(&message).await.is_err()
                    {
                        break;
                    }
                }
                Some(Outgoing::Close) | None => {
                    flush(control.take()).await;
                    connection.close(0_u32.into(), b"");
                    break;
                }
            },
            _ = connection.closed() => break,
        }
    }
    tasks.abort_all();
    let _ = shared.inbound.send(Inbound::Closed(id));
}

async fn flush(control: Option<MessageSender>) {
    if let Some(sender) = control {
        let mut stream = sender.into_stream();
        if stream.finish().is_ok() {
            let _ = tokio::time::timeout(FLUSH, stream.stopped()).await;
        }
    }
}

async fn bidirectional(
    id: ConnId,
    connection: Connection,
    shared: Arc<Shared>,
    control: oneshot::Sender<MessageSender>,
) {
    let mut control = Some(control);
    while connection.close_reason().is_none() {
        let Ok((channel, sender, receiver)) = accept_bi(&connection).await else {
            continue;
        };
        match channel {
            Channel::Control => {
                if let Some(control) = control.take()
                    && control.send(sender).is_ok()
                {
                    tokio::spawn(read_control(id, receiver, shared.clone()));
                }
            }
            Channel::Clipboard => {
                tokio::spawn(serve_clipboard(shared.clone(), id, sender, receiver));
            }
            Channel::File => {
                tokio::spawn(serve_file(shared.clone(), id, sender, receiver));
            }
            Channel::Input | Channel::Events | Channel::Refine => {}
        }
    }
}

async fn read_control(id: ConnId, mut receiver: MessageReceiver, shared: Arc<Shared>) {
    while let Ok(Some(message)) = receiver.next::<ClientMessage>().await {
        shared.signal(HostSignal::Client { conn: id, message });
    }
}

async fn unidirectional(id: ConnId, connection: Connection, shared: Arc<Shared>) {
    while connection.close_reason().is_none() {
        if let Ok((Channel::Input, receiver)) = accept_uni(&connection).await {
            tokio::spawn(read_input(id, receiver, shared.clone()));
        }
    }
}

async fn read_input(id: ConnId, mut receiver: MessageReceiver, shared: Arc<Shared>) {
    while let Ok(Some(event)) = receiver.next::<InputEvent>().await {
        shared.to_input(id, InputSignal::Event(event));
    }
}

async fn datagrams(id: ConnId, connection: Connection, shared: Arc<Shared>) {
    while let Ok(bytes) = connection.read_datagram().await {
        match ViewerDatagram::parse(bytes) {
            Ok(ViewerDatagram::Pointer(pointer)) => shared.to_input(id, InputSignal::Pointer(pointer)),
            Ok(datagram) => shared.to_media_from(id, MediaSignal::Datagram(datagram)),
            Err(_) => {}
        }
    }
}
