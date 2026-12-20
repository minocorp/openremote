use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use openremote_media::{
    AudioBackend, AudioSink, BackendFailure, Bytes, CallError, ClipboardData, ClipboardFormat,
    ClipboardProvider, ClipboardSink, Clock, CursorPosition, CursorShape, DisplayBackend, DisplayInfo,
    DisplaySink, EncodedFrame, HandoffDone, Rect, RefineTile, StreamBackend, StreamSink, SystemBackend,
    SystemSink, SystemState,
};
use openremote_proto::ipc::SetupStep;
use openremote_store::{load, save};
use parking_lot::Mutex;
use quinn::Connection;
use tokio::sync::oneshot;

use super::Shared;
use super::transfer::fetch_viewer_clipboard;
use crate::audio::OpusPacketizer;
use crate::config::DisplayJournal;
use crate::machine::{DisplayOp, HostSignal, StreamOp, SystemOp};
use crate::media::{MediaSignal, StreamCall};
use crate::platform::SetupSteps;

pub(super) const JOURNAL_FILE: &str = "display-journal.json";

pub(crate) enum BackendOp {
    Stream(StreamOp),
    Call(StreamCall),
    Display(DisplayOp),
    System(SystemOp),
    Audio(bool),
    WatchClipboard(bool),
    Promise {
        connection: Connection,
        offer_id: u64,
        formats: Vec<ClipboardFormat>,
    },
    Setup(SetupStep, oneshot::Sender<Result<(), CallError>>),
    Stop,
}

pub(super) struct Backends {
    pub(super) stream: Box<dyn StreamBackend>,
    pub(super) displays: Box<dyn DisplayBackend>,
    pub(super) system: Box<dyn SystemBackend>,
    pub(super) audio: Box<dyn AudioBackend>,
    pub(super) setup: Box<dyn SetupSteps>,
    pub(super) journal: PathBuf,
    pub(super) shared: Arc<Shared>,
    pub(super) runtime: tokio::runtime::Handle,
}

impl Backends {
    pub(super) fn run(mut self, ops: &Receiver<(BackendOp, HandoffDone)>) {
        self.displays.watch(Box::new(Watcher(self.shared.clone())));
        self.system.watch(Box::new(Watcher(self.shared.clone())));
        while let Ok((op, done)) = ops.recv() {
            if matches!(op, BackendOp::Stop) {
                return;
            }
            self.execute(op);
            done.finish();
        }
    }

    fn execute(&mut self, op: BackendOp) {
        match op {
            BackendOp::Stream(op) => self.stream(op),
            BackendOp::Call(call) => self.call(&call),
            BackendOp::Display(op) => self.display(op),
            BackendOp::System(op) => self.system(op),
            BackendOp::Audio(on) => self.audio(on),
            BackendOp::WatchClipboard(on) => {
                let mut clipboard = self.shared.clipboard.lock();
                if on {
                    let _ = clipboard.watch(Box::new(Watcher(self.shared.clone())));
                } else {
                    clipboard.unwatch();
                }
            }
            BackendOp::Promise {
                connection,
                offer_id,
                formats,
            } => {
                let provider = ViewerClipboard {
                    connection,
                    offer_id,
                    runtime: self.runtime.clone(),
                    clock: self.shared.clock.clone(),
                };
                let _ = self.shared.clipboard.lock().promise(&formats, Box::new(provider));
            }
            BackendOp::Setup(step, reply) => {
                let _ = reply.send(self.setup.run(step));
            }
            BackendOp::Stop => {}
        }
    }

    fn stream(&mut self, op: StreamOp) {
        match op {
            StreamOp::Prepare(display) => {
                let _ = self.stream.prepare(display);
            }
            StreamOp::Start(request) => {
                let epoch = request.epoch;
                let sink = Box::new(Sink {
                    epoch,
                    shared: self.shared.clone(),
                });
                let result = self.stream.start(request, sink);
                self.shared.signal(HostSignal::StreamStarted { epoch, result });
            }
            StreamOp::Stop => self.stream.stop(),
        }
    }

    fn call(&mut self, call: &StreamCall) {
        match *call {
            StreamCall::SetBitrate(bps) => self.stream.set_bitrate(bps),
            StreamCall::SetFps(fps) => self.stream.set_fps(fps),
            StreamCall::HoldEncoding(on) => self.stream.hold_encoding(on),
            StreamCall::RequestKeyframe => self.stream.request_keyframe(),
            StreamCall::ReferenceLtr(frame) => self.stream.reference_ltr(frame),
            StreamCall::CaptureTiles(ref rects) => self.stream.capture_tiles(rects),
        }
    }

    fn display(&mut self, op: DisplayOp) {
        match op {
            DisplayOp::WriteJournal => {
                let journal = DisplayJournal {
                    arrangement: Some(self.displays.snapshot()),
                    session_virtual: None,
                };
                let ok = save(&self.journal, &journal).is_ok();
                self.shared.signal(HostSignal::Journaled(ok));
            }
            DisplayOp::JournalVirtual(id) => {
                if let Ok(mut journal) = load::<DisplayJournal>(&self.journal) {
                    journal.session_virtual = id;
                    let _ = save(&self.journal, &journal);
                }
            }
            DisplayOp::RestoreJournal => {
                let journal = load::<DisplayJournal>(&self.journal).unwrap_or_default();
                if let Some(id) = journal.session_virtual {
                    self.displays.destroy_virtual(id);
                }
                if let Some(arrangement) = journal.arrangement {
                    let _ = self.displays.restore(&arrangement);
                }
                let _ = std::fs::remove_file(&self.journal);
            }
            DisplayOp::CreateVirtual(mode, purpose) => {
                let result = self.displays.create_virtual(mode);
                if result.is_ok() {
                    self.shared.signal(HostSignal::Displays(self.displays.displays()));
                }
                self.shared.signal(HostSignal::VirtualCreated { purpose, result });
            }
            DisplayOp::ResizeVirtual(id, mode) => {
                let _ = self.displays.resize_virtual(id, mode);
            }
            DisplayOp::SetMode(id, mode) => {
                let _ = self.displays.set_mode(id, mode);
            }
            DisplayOp::Destroy(id) => self.displays.destroy_virtual(id),
        }
    }

    fn system(&mut self, op: SystemOp) {
        match op {
            SystemOp::Indicator(indicator) => self.system.set_indicator(indicator),
            SystemOp::HoldAwake(on) => self.system.hold_awake(on),
            SystemOp::LockScreen => {
                let _ = self.system.lock_screen();
            }
        }
    }

    fn audio(&mut self, on: bool) {
        if !on {
            self.audio.stop();
            return;
        }
        if let Ok(packetizer) = OpusPacketizer::new() {
            let sink = Box::new(Microphone {
                packetizer: Mutex::new(packetizer),
                shared: self.shared.clone(),
            });
            let _ = self.audio.start(sink);
        }
    }
}

struct Sink {
    epoch: u16,
    shared: Arc<Shared>,
}

impl StreamSink for Sink {
    fn frame(&self, frame: EncodedFrame) {
        self.shared.to_media(MediaSignal::Frame(frame));
    }

    fn dirty(&self, frame: u32, rects: &[Rect]) {
        self.shared.to_media(MediaSignal::Dirty {
            epoch: self.epoch,
            frame,
            rects: rects.to_vec(),
        });
    }

    fn cursor_shape(&self, shape: CursorShape) {
        self.shared.to_media(MediaSignal::CursorShape(shape));
    }

    fn cursor_position(&self, position: CursorPosition) {
        self.shared.to_media(MediaSignal::CursorPosition(position));
    }

    fn tiles(&self, frame: u32, tiles: Vec<RefineTile>) {
        self.shared.to_media(MediaSignal::Tiles {
            epoch: self.epoch,
            frame,
            tiles,
        });
    }

    fn failed(&self, _failure: BackendFailure) {
        self.shared.signal(HostSignal::StreamFailed { epoch: self.epoch });
    }
}

struct Microphone {
    packetizer: Mutex<OpusPacketizer>,
    shared: Arc<Shared>,
}

impl AudioSink for Microphone {
    fn pcm(&self, capture_us: u64, samples: &[f32]) {
        self.packetizer
            .lock()
            .push(capture_us, samples, |capture_us, packet| {
                self.shared.to_media(MediaSignal::Audio {
                    capture_us,
                    payload: Bytes::from(packet),
                });
            });
    }
}

struct Watcher(Arc<Shared>);

impl DisplaySink for Watcher {
    fn changed(&self, displays: Vec<DisplayInfo>) {
        self.0.signal(HostSignal::Displays(displays));
    }
}

impl SystemSink for Watcher {
    fn changed(&self, state: SystemState) {
        self.0.signal(HostSignal::System(state));
    }

    fn end_requested(&self) {
        self.0.signal(HostSignal::EndRequested);
    }
}

impl ClipboardSink for Watcher {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        self.0.signal(HostSignal::ClipboardChanged(formats));
    }
}

struct ViewerClipboard {
    connection: Connection,
    offer_id: u64,
    runtime: tokio::runtime::Handle,
    clock: Clock,
}

impl ClipboardProvider for ViewerClipboard {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let connection = self.connection.clone();
        let offer_id = self.offer_id;
        let clock = self.clock.clone();
        self.runtime.spawn(async move {
            let fetched = tokio::time::timeout(
                super::transfer::CLIPBOARD_WAIT,
                fetch_viewer_clipboard(&connection, offer_id, format),
            )
            .await
            .unwrap_or(Err(CallError::TimedOut));
            let taken = clock.next_hand_back();
            if sender.send(fetched).is_ok() {
                taken.wait();
            }
        });
        self.clock.hand_back();
        let answered = receiver.recv();
        self.clock.hand_back();
        answered.unwrap_or(Err(CallError::TimedOut))
    }
}
