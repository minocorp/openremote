use std::sync::Arc;

use openremote_media::{ClipboardData, ClipboardFormat, Role};
use openremote_proto::StateMachine;
use openremote_proto::wire::{HostEvent, RefineHeader, RefineTile};
use openremote_transport::{Channel, CongestionLink, congestion_link, open_uni};
use quinn::Connection;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::backends::BackendOp;
use super::{Routes, Shared, sleep_until};
use crate::input::{InputCommand, InputMachine, InputSignal};
use crate::machine::{Attachment, ConnId, HostSignal};
use crate::media::{MediaCommand, MediaConfig, MediaMachine, MediaSignal, RefineOp, TransportStats};

const DEFAULT_DATAGRAM: usize = 1_200;

#[derive(Debug)]
pub(super) struct Attached {
    conn: ConnId,
    pub(super) media: mpsc::UnboundedSender<MediaSignal>,
    input: mpsc::UnboundedSender<InputSignal>,
    pub(super) events: mpsc::UnboundedSender<HostEvent>,
    tasks: [JoinHandle<()>; 2],
}

impl Attached {
    pub(super) fn new(shared: &Arc<Shared>, attachment: Attachment, connection: &Connection) -> Self {
        let (media, media_inbox) = mpsc::unbounded_channel();
        let (input, input_inbox) = mpsc::unbounded_channel();
        let (events, events_inbox) = mpsc::unbounded_channel();
        *shared.routes.lock() = Some(Routes {
            conn: attachment.conn,
            media: media.clone(),
            input: input.clone(),
        });
        let machine = MediaMachine::new(MediaConfig {
            max_datagram_size: connection.max_datagram_size().unwrap_or(DEFAULT_DATAGRAM),
            fec: attachment.fec,
            audio: attachment.audio,
            data_saver: attachment.data_saver,
            start_bps: attachment.start_bps,
            input_seq: attachment.input_seq,
        });
        let link = congestion_link(connection);
        if let Some(link) = &link {
            link.set_target_bps(u64::from(attachment.start_bps));
        }
        let policy = shared.input.lock().policy();
        let input_machine = InputMachine::new(attachment.role == Role::Control, policy, attachment.input_seq);
        let media_task = tokio::spawn(drive_media(
            attachment.conn,
            machine,
            media_inbox,
            (connection.clone(), link),
            events.clone(),
            shared.clone(),
        ));
        tokio::spawn(drive_input(
            input_machine,
            input_inbox,
            media.clone(),
            shared.clone(),
        ));
        let events_task = tokio::spawn(write_events(connection.clone(), events_inbox));
        Self {
            conn: attachment.conn,
            media,
            input,
            events,
            tasks: [media_task, events_task],
        }
    }

    pub(super) fn detach(self, shared: &Shared) {
        let mut routes = shared.routes.lock();
        if routes.as_ref().is_some_and(|routes| routes.conn == self.conn) {
            *routes = None;
        }
        let _ = self.input.send(InputSignal::Detach);
        for task in self.tasks {
            task.abort();
        }
    }
}

async fn drive_media(
    conn: ConnId,
    mut machine: MediaMachine,
    mut inbox: mpsc::UnboundedReceiver<MediaSignal>,
    (connection, link): (Connection, Option<Arc<CongestionLink>>),
    events: mpsc::UnboundedSender<HostEvent>,
    shared: Arc<Shared>,
) {
    let mut refine: Option<oneshot::Sender<()>> = None;
    let mut out = Vec::new();
    loop {
        let deadline = machine.next_deadline();
        let signal = tokio::select! {
            signal = inbox.recv() => match signal {
                Some(signal) => signal,
                None => break,
            },
            () = sleep_until(&shared.clock, deadline) => MediaSignal::Tick(TransportStats {
                send_buffer_space: connection.datagram_send_buffer_space(),
                srtt_us: u64::try_from(connection.rtt().as_micros()).unwrap_or(u64::MAX),
                lost_bytes_total: link.as_ref().map_or(0, |link| link.lost_bytes()),
            }),
        };
        let now_us = shared.clock.now_us();
        shared.rings.media.lock().push(now_us, &signal);
        machine.handle(now_us, signal, &mut out);
        for command in out.drain(..) {
            match command {
                MediaCommand::Datagram(datagram) => {
                    let _ = connection.send_datagram(datagram);
                }
                MediaCommand::Event(event) => {
                    let _ = events.send(event);
                }
                MediaCommand::Refine(op) => {
                    if let Some(reset) = refine.take() {
                        let _ = reset.send(());
                    }
                    if let RefineOp::Send { header, tiles } = op {
                        let (reset, cancelled) = oneshot::channel();
                        refine = Some(reset);
                        tokio::spawn(write_refine(connection.clone(), header, tiles, cancelled));
                    }
                }
                MediaCommand::Stream(call) => shared.backend_from(conn, BackendOp::Call(call)),
                MediaCommand::CongestionTarget(bps) => {
                    if let Some(link) = &link {
                        link.set_target_bps(u64::from(bps));
                    }
                }
                MediaCommand::Host(signal) => shared.signal_from(conn, signal),
            }
        }
    }
}

async fn write_refine(
    connection: Connection,
    header: RefineHeader,
    tiles: Vec<RefineTile>,
    mut cancelled: oneshot::Receiver<()>,
) {
    let Ok(mut sender) = open_uni(&connection, Channel::Refine).await else {
        return;
    };
    let mut written = sender.send(&header).await.is_ok();
    for tile in &tiles {
        if !written {
            return;
        }
        let reset = tokio::select! {
            result = sender.send(tile) => {
                written = result.is_ok();
                false
            }
            _ = &mut cancelled => true,
        };
        if reset {
            let _ = sender.into_stream().reset(0_u32.into());
            return;
        }
    }
    let _ = sender.finish();
}

async fn write_events(connection: Connection, mut inbox: mpsc::UnboundedReceiver<HostEvent>) {
    let Some(first) = inbox.recv().await else {
        return;
    };
    let Ok(mut sender) = open_uni(&connection, Channel::Events).await else {
        return;
    };
    let mut next = Some(first);
    while let Some(event) = next {
        if sender.send(&event).await.is_err() {
            return;
        }
        next = inbox.recv().await;
    }
}

async fn drive_input(
    mut machine: InputMachine,
    mut inbox: mpsc::UnboundedReceiver<InputSignal>,
    media: mpsc::UnboundedSender<MediaSignal>,
    shared: Arc<Shared>,
) {
    let mut out = Vec::new();
    loop {
        let deadline = machine.next_deadline();
        let signal = tokio::select! {
            signal = inbox.recv() => match signal {
                Some(signal) => signal,
                None => break,
            },
            () = sleep_until(&shared.clock, deadline) => InputSignal::Tick,
        };
        let mut pending = Some(signal);
        while let Some(signal) = pending.take() {
            let now_us = shared.clock.now_us();
            shared.rings.input.lock().push(now_us, &signal);
            machine.handle(now_us, signal, &mut out);
            for command in out.drain(..) {
                if let Some(result) = execute(command, &media, &shared) {
                    pending = Some(result);
                }
            }
        }
    }
}

fn execute(
    command: InputCommand,
    media: &mpsc::UnboundedSender<MediaSignal>,
    shared: &Shared,
) -> Option<InputSignal> {
    match command {
        InputCommand::Inject(input) => {
            let _ = shared.input.lock().inject(&input);
        }
        InputCommand::TypeText(text) => {
            return Some(InputSignal::Typed(shared.input.lock().type_text(&text)));
        }
        InputCommand::PasteText { text, save } => {
            let mut clipboard = shared.clipboard.lock();
            let saved = if save {
                [
                    ClipboardFormat::Text,
                    ClipboardFormat::Html,
                    ClipboardFormat::Png,
                    ClipboardFormat::Files,
                ]
                .into_iter()
                .filter_map(|format| clipboard.read(format).ok())
                .collect()
            } else {
                Vec::new()
            };
            let written = clipboard.write(&[ClipboardData::Text(text)]).map(|()| saved);
            return Some(InputSignal::Pasted(written));
        }
        InputCommand::RestoreClipboard(saved) => {
            let _ = shared.clipboard.lock().write(&saved);
        }
        InputCommand::ReleaseAll => shared.input.lock().release_all(),
        InputCommand::SecureAttention => {
            let _ = shared.input.lock().secure_attention();
        }
        InputCommand::Applied(seq) => {
            let _ = media.send(MediaSignal::InputApplied(seq));
            shared.signal(HostSignal::InputApplied(seq));
        }
    }
    None
}
