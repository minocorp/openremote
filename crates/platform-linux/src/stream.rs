use std::{
    fmt,
    sync::{Arc, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

use bytes::Bytes;
use openremote_media::{
    BackendFailure, CallError, CodecCaps, CursorPosition, CursorShape, EncodedFrame, Rect, RefineTile, Size,
    StreamBackend, StreamParams, StreamRequest, StreamSink,
    bitstream::SpsFormat,
    refine,
    schedule::{self, EncodeSchedule},
};

use crate::{
    capture::{Capture, CaptureEvent, CaptureSource, Screen},
    clock::monotonic_us,
    encode::{self, EncoderConfig, VideoEncoder},
    error::LinuxError,
    frame::{Pixels, rgba_region},
    pointer::{CursorTracker, Region},
    rtkit,
};

const START_WAIT: Duration = Duration::from_secs(3);
const PREPARED_FPS: u32 = 60;
const PREPARED_BITRATE: u32 = 20_000_000;
const ENCODES_IN_FLIGHT: u32 = 1;

type EncoderOpener = fn(EncoderConfig) -> Result<Box<dyn VideoEncoder>, LinuxError>;

pub(crate) struct CaptureStreamBackend {
    source: Box<dyn CaptureSource>,
    caps: CodecCaps,
    open_encoder: EncoderOpener,
    session: Option<Session>,
}

struct Session {
    display: u32,
    config: EncoderConfig,
    capture: Option<Box<dyn Capture>>,
    worker: Worker,
}

struct Worker {
    sender: mpsc::Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

enum Message {
    Captured(CaptureEvent),
    Start {
        epoch: u16,
        sink: Arc<dyn StreamSink>,
        reply: mpsc::Sender<SpsFormat>,
    },
    Hold(bool),
    Keyframe,
    Bitrate(u32),
    Fps(u32),
    Tiles(Vec<Rect>),
    Quit,
}

struct Streaming {
    epoch: u16,
    sink: Arc<dyn StreamSink>,
    failed: bool,
}

struct StreamLoop {
    encoder: Box<dyn VideoEncoder>,
    config: EncoderConfig,
    display: u32,
    screen: Size,
    schedule: EncodeSchedule<Arc<Pixels>>,
    pending: Vec<schedule::Encode<Arc<Pixels>>>,
    streaming: Option<Streaming>,
    last_encoded: Option<(u32, Arc<Pixels>)>,
    cursor: CursorState,
    tiles: mpsc::Sender<TileJob>,
}

#[derive(Default)]
struct CursorState {
    shape: Option<CursorShape>,
    position: Option<CursorPosition>,
    tracker: CursorTracker,
}

struct TileJob {
    frame: u32,
    pieces: Vec<(Rect, Vec<u8>)>,
    sink: Arc<dyn StreamSink>,
}

impl CaptureStreamBackend {
    pub(crate) fn new(source: Box<dyn CaptureSource>, caps: CodecCaps) -> Self {
        Self::with_encoder(source, caps, encode::open)
    }

    fn with_encoder(source: Box<dyn CaptureSource>, caps: CodecCaps, open_encoder: EncoderOpener) -> Self {
        Self {
            source,
            caps,
            open_encoder,
            session: None,
        }
    }

    fn screen(&self, display: u32) -> Result<Screen, CallError> {
        self.source.screen(display).ok_or(CallError::NotFound)
    }

    fn open(
        &mut self,
        display: u32,
        screen: Screen,
        config: EncoderConfig,
    ) -> Result<&mut Session, LinuxError> {
        self.session = None;
        let encoder = (self.open_encoder)(config)?;
        let session = Session::open(self.source.as_mut(), encoder, display, screen, config)?;
        Ok(self.session.insert(session))
    }

    fn send(&self, message: Message) {
        if let Some(session) = &self.session {
            session.worker.send(message);
        }
    }
}

impl fmt::Debug for CaptureStreamBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CaptureStreamBackend")
            .field("caps", &self.caps)
            .field("display", &self.session.as_ref().map(|session| session.display))
            .finish_non_exhaustive()
    }
}

impl StreamBackend for CaptureStreamBackend {
    fn caps(&self) -> CodecCaps {
        self.caps.clone()
    }

    fn prepare(&mut self, display: u32) -> Result<(), CallError> {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.display == display)
        {
            return Ok(());
        }
        let screen = self.screen(display)?;
        let config = prepared_config(&self.caps, screen).ok_or(CallError::Unsupported)?;
        self.open(display, screen, config)?;
        Ok(())
    }

    fn start(
        &mut self,
        request: StreamRequest,
        sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        let screen = self.screen(request.display)?;
        let config = requested_config(&request, screen);
        let reusable = self
            .session
            .as_ref()
            .is_some_and(|session| session.serves(request.display, &config));
        let session = match self.session.as_mut() {
            Some(session) if reusable => session,
            _ => self.open(request.display, screen, config)?,
        };
        session.set_bitrate(request.bitrate);
        session.set_fps(request.fps);
        let format = session.start(request.epoch, Arc::from(sink))?;
        Ok(StreamParams {
            codec: config.codec,
            chroma: format.chroma,
            bit_depth: format.bit_depth,
            pixel_size: config.size,
            fps: request.fps,
            color: config.color,
            ltr: false,
        })
    }

    fn stop(&mut self) {
        self.session = None;
    }

    fn set_bitrate(&mut self, bps: u32) {
        if let Some(session) = &mut self.session {
            session.set_bitrate(bps);
        }
    }

    fn set_fps(&mut self, fps: u32) {
        if let Some(session) = &mut self.session {
            session.set_fps(fps);
        }
    }

    fn hold_encoding(&mut self, on: bool) {
        self.send(Message::Hold(on));
    }

    fn request_keyframe(&mut self) {
        self.send(Message::Keyframe);
    }

    fn reference_ltr(&mut self, _frame: u32) {}

    fn capture_tiles(&mut self, rects: &[Rect]) {
        self.send(Message::Tiles(rects.to_vec()));
    }
}

fn prepared_config(caps: &CodecCaps, screen: Screen) -> Option<EncoderConfig> {
    let cap = caps.encode.iter().find(|cap| screen.size.fits_within(cap.max))?;
    Some(EncoderConfig {
        codec: cap.codec,
        chroma: cap.chroma,
        bit_depth: cap.bit_depth,
        size: screen.size,
        fps: PREPARED_FPS.min(cap.max_fps),
        bitrate: PREPARED_BITRATE,
        color: screen.color,
    })
}

const fn requested_config(request: &StreamRequest, screen: Screen) -> EncoderConfig {
    EncoderConfig {
        codec: request.codec,
        chroma: request.chroma,
        bit_depth: request.bit_depth,
        size: request.pixel_size,
        fps: request.fps,
        bitrate: request.bitrate,
        color: screen.color,
    }
}

impl Session {
    fn open(
        source: &mut dyn CaptureSource,
        encoder: Box<dyn VideoEncoder>,
        display: u32,
        screen: Screen,
        config: EncoderConfig,
    ) -> Result<Self, LinuxError> {
        let worker = Worker::spawn(encoder, config, display, screen.size)?;
        let captured = worker.sender.clone();
        let capture = source.start(
            display,
            config.fps,
            Arc::new(move |event| {
                let _ = captured.send(Message::Captured(event));
            }),
        )?;
        Ok(Self {
            display,
            config,
            capture: Some(capture),
            worker,
        })
    }

    fn serves(&self, display: u32, config: &EncoderConfig) -> bool {
        self.display == display
            && self.config.codec == config.codec
            && self.config.chroma == config.chroma
            && self.config.bit_depth == config.bit_depth
            && self.config.size == config.size
            && self.config.color == config.color
    }

    fn set_bitrate(&mut self, bps: u32) {
        if self.config.bitrate != bps {
            self.config.bitrate = bps;
            self.worker.send(Message::Bitrate(bps));
        }
    }

    fn set_fps(&mut self, fps: u32) {
        if self.config.fps == fps {
            return;
        }
        self.config.fps = fps;
        self.worker.send(Message::Fps(fps));
        if let Some(capture) = &mut self.capture {
            capture.set_fps(fps);
        }
    }

    fn start(&self, epoch: u16, sink: Arc<dyn StreamSink>) -> Result<SpsFormat, LinuxError> {
        let (reply, answer) = mpsc::channel();
        self.worker.send(Message::Start { epoch, sink, reply });
        answer
            .recv_timeout(START_WAIT)
            .map_err(|_| LinuxError::Unavailable("stream worker"))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.capture = None;
        self.worker.send(Message::Quit);
        if let Some(thread) = self.worker.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Worker {
    fn spawn(
        encoder: Box<dyn VideoEncoder>,
        config: EncoderConfig,
        display: u32,
        screen: Size,
    ) -> Result<Self, LinuxError> {
        let (sender, receiver) = mpsc::channel();
        let tiles = spawn_tile_thread()?;
        let thread = thread::Builder::new()
            .name("openremote-stream".into())
            .spawn(move || {
                rtkit::raise_current_thread();
                StreamLoop {
                    encoder,
                    config,
                    display,
                    screen,
                    schedule: EncodeSchedule::new(ENCODES_IN_FLIGHT),
                    pending: Vec::new(),
                    streaming: None,
                    last_encoded: None,
                    cursor: CursorState::default(),
                    tiles,
                }
                .run(&receiver);
            })?;
        Ok(Self {
            sender,
            thread: Some(thread),
        })
    }

    fn send(&self, message: Message) {
        let _ = self.sender.send(message);
    }
}

fn spawn_tile_thread() -> Result<mpsc::Sender<TileJob>, LinuxError> {
    let (sender, receiver) = mpsc::channel::<TileJob>();
    thread::Builder::new()
        .name("openremote-tiles".into())
        .spawn(move || {
            for job in receiver {
                let tiles: Vec<RefineTile> = job
                    .pieces
                    .into_iter()
                    .filter_map(|(rect, rgba)| {
                        refine::encode(rect, &rgba)
                            .ok()
                            .map(|qoi| RefineTile { rect, qoi })
                    })
                    .collect();
                job.sink.tiles(job.frame, tiles);
            }
        })?;
    Ok(sender)
}

impl StreamLoop {
    fn run(mut self, receiver: &mpsc::Receiver<Message>) {
        while let Ok(message) = receiver.recv() {
            let mut quit = self.handle(message);
            while !quit && let Ok(next) = receiver.try_recv() {
                quit = self.handle(next);
            }
            if quit {
                break;
            }
            self.encode_pending();
        }
    }

    fn handle(&mut self, message: Message) -> bool {
        match message {
            Message::Captured(event) => self.captured(event),
            Message::Start { epoch, sink, reply } => self.start(epoch, sink, &reply),
            Message::Hold(on) => self.feed(schedule::Event::Hold(on)),
            Message::Keyframe => self.feed(schedule::Event::KeyframeRequested),
            Message::Bitrate(bps) => {
                self.config.bitrate = bps;
                self.adjust(|encoder| encoder.set_bitrate(bps));
            }
            Message::Fps(fps) => {
                self.config.fps = fps;
                self.adjust(|encoder| encoder.set_fps(fps));
            }
            Message::Tiles(rects) => self.capture_tiles(&rects),
            Message::Quit => return true,
        }
        false
    }

    fn feed(&mut self, event: schedule::Event<Arc<Pixels>>) {
        self.pending.extend(self.schedule.handle(event));
    }

    fn adjust(&mut self, change: impl FnOnce(&mut dyn VideoEncoder) -> Result<(), LinuxError>) {
        if let Err(error) = change(self.encoder.as_mut()) {
            tracing::warn!(%error, "could not adjust the encoder");
        }
    }

    fn start(&mut self, epoch: u16, sink: Arc<dyn StreamSink>, reply: &mpsc::Sender<SpsFormat>) {
        self.cursor.tracker = CursorTracker::default();
        if let Some(shape) = self.cursor.shape.clone()
            && self.cursor.tracker.new_shape(&shape)
        {
            sink.cursor_shape(shape);
        }
        if let Some(position) = self.cursor.position
            && self.cursor.tracker.moved(position)
        {
            sink.cursor_position(position);
        }
        self.streaming = Some(Streaming {
            epoch,
            sink,
            failed: false,
        });
        let _ = reply.send(self.encoder.format());
        self.feed(schedule::Event::Started {
            frame: self.config.size,
        });
    }

    fn captured(&mut self, event: CaptureEvent) {
        match event {
            CaptureEvent::Frame(frame) => self.feed(schedule::Event::Captured(schedule::Capture {
                image: frame.pixels,
                at_us: frame.at_us,
                dirty: frame.dirty,
            })),
            CaptureEvent::CursorShape(shape) => {
                self.cursor.shape = Some(shape.clone());
                if let Some(streaming) = &self.streaming
                    && self.cursor.tracker.new_shape(&shape)
                {
                    streaming.sink.cursor_shape(shape);
                }
            }
            CaptureEvent::CursorMoved { x, y, visible } => {
                let position = self.cursor_position(x, y, visible);
                self.cursor.position = Some(position);
                if let Some(streaming) = &self.streaming
                    && self.cursor.tracker.moved(position)
                {
                    streaming.sink.cursor_position(position);
                }
            }
            CaptureEvent::Stopped => self.fail(BackendFailure::CaptureLost),
        }
    }

    fn cursor_position(&self, x: i32, y: i32, visible: bool) -> CursorPosition {
        let region = Region {
            x: 0,
            y: 0,
            w: self.screen.w,
            h: self.screen.h,
        };
        let mut position = region.cursor(self.display, f64::from(x), f64::from(y));
        position.visible &= visible;
        position
    }

    fn encode_pending(&mut self) {
        while let Some(job) = self.pending.pop() {
            self.encode(job);
            self.feed(schedule::Event::Encoded);
        }
    }

    fn encode(&mut self, job: schedule::Encode<Arc<Pixels>>) {
        let Some(streaming) = self.streaming.as_ref().filter(|streaming| !streaming.failed) else {
            return;
        };
        match self.encoder.encode(&job.image, job.keyframe) {
            Ok(encoded) => {
                let frame = EncodedFrame {
                    epoch: streaming.epoch,
                    frame: job.frame,
                    keyframe: encoded.keyframe,
                    ltr: false,
                    capture_us: job.capture_us,
                    ready_us: monotonic_us(),
                    data: Bytes::from(encoded.data),
                };
                streaming.sink.frame(frame);
                if !job.dirty.is_empty() {
                    streaming.sink.dirty(job.frame, &job.dirty);
                }
                self.last_encoded = Some((job.frame, job.image));
            }
            Err(error) => {
                tracing::error!(%error, "encoding failed");
                self.fail(BackendFailure::EncoderLost);
            }
        }
    }

    fn fail(&mut self, failure: BackendFailure) {
        if let Some(streaming) = &mut self.streaming
            && !streaming.failed
        {
            streaming.failed = true;
            streaming.sink.failed(failure);
        }
    }

    fn capture_tiles(&mut self, rects: &[Rect]) {
        let Some(streaming) = &self.streaming else {
            return;
        };
        let Some((frame, pixels)) = &self.last_encoded else {
            return;
        };
        if pixels.size() != self.config.size {
            return;
        }
        let bounds = Rect::new(0, 0, self.config.size.w, self.config.size.h);
        let mut pieces = Vec::new();
        for rect in rects.iter().filter_map(|rect| rect.intersect(bounds)) {
            let rgba = match pixels.as_ref() {
                Pixels::Memory(memory) => rgba_region(memory, rect),
                Pixels::Dmabuf(_) => self.encoder.read_rgba(pixels, rect).ok(),
            };
            pieces.extend(rgba.map(|rgba| (rect, rgba)));
        }
        let _ = self.tiles.send(TileJob {
            frame: *frame,
            pieces,
            sink: Arc::clone(&streaming.sink),
        });
    }
}

#[cfg(test)]
mod tests;
