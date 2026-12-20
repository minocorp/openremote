use std::{
    fmt,
    path::Path,
    sync::{Arc, mpsc},
    thread::JoinHandle,
    time::Duration,
};

use objc2_core_graphics::CGDisplayBounds;
use openremote_media::{
    BackendFailure, Bytes, CallError, CodecCaps, ColorSpace, EncodedFrame, Rect, RefineTile, StreamBackend,
    StreamParams, StreamRequest, StreamSink,
    bitstream::SpsFormat,
    refine,
    schedule::{Capture, Encode, EncodeSchedule, Event},
};

use crate::{
    capture::{self, CaptureEvent, CaptureSettings, ScreenCapture},
    cursor::CursorWatch,
    display_ids::Screen,
    encoder::{EncodeResult, Encoder, EncoderConfig},
    error::AppleError,
    pixels::SendablePixelBuffer,
    probe, surface, system,
};

const START_WAIT: Duration = Duration::from_secs(3);
const PREPARED_FPS: u32 = 60;
const ENCODES_IN_FLIGHT: u32 = 2;
const PREPARED_BITRATE: u32 = 20_000_000;

pub struct ScreenStreamBackend {
    caps: CodecCaps,
    session: Option<Session>,
}

struct Session {
    display: Screen,
    config: EncoderConfig,
    cursor: Option<CursorWatch>,
    capture: Option<ScreenCapture>,
    driver: Driver,
}

enum Message {
    Captured(Capture<SendablePixelBuffer>),
    CaptureStopped,
    Start {
        epoch: u16,
        sink: Arc<dyn StreamSink>,
        reply: mpsc::Sender<Result<SpsFormat, AppleError>>,
    },
    Encoded {
        frame: u32,
        capture_us: u64,
        ready_us: u64,
        result: EncodeResult,
    },
    Hold(bool),
    Keyframe,
    Bitrate(u32),
    Fps(u32),
    Tiles(Vec<Rect>),
    Quit,
}

struct Driver {
    sender: mpsc::Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

struct Streaming {
    epoch: u16,
    sink: Arc<dyn StreamSink>,
    reply: Option<mpsc::Sender<Result<SpsFormat, AppleError>>>,
    failed: bool,
}

struct EncodeLoop {
    encoder: Encoder,
    config: EncoderConfig,
    schedule: EncodeSchedule<SendablePixelBuffer>,
    streaming: Option<Streaming>,
    last_encoded: Option<(u32, SendablePixelBuffer)>,
    sender: mpsc::Sender<Message>,
    tiles: mpsc::Sender<TileJob>,
}

struct TileJob {
    frame: u32,
    image: SendablePixelBuffer,
    rects: Vec<Rect>,
    sink: Arc<dyn StreamSink>,
}

impl ScreenStreamBackend {
    pub fn new(caps_cache: &Path) -> Self {
        Self::with_caps(probe::codec_caps(caps_cache))
    }

    pub(crate) const fn with_caps(caps: CodecCaps) -> Self {
        Self { caps, session: None }
    }

    fn open(&mut self, display: Screen, config: EncoderConfig) -> Result<&mut Session, AppleError> {
        self.session = None;
        Ok(self.session.insert(Session::open(display, config)?))
    }
}

impl fmt::Debug for ScreenStreamBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ScreenStreamBackend")
            .field("caps", &self.caps)
            .field(
                "display",
                &self.session.as_ref().map(|session| session.display.wire),
            )
            .finish()
    }
}

impl StreamBackend for ScreenStreamBackend {
    fn caps(&self) -> CodecCaps {
        self.caps.clone()
    }

    fn prepare(&mut self, display: u32) -> Result<(), CallError> {
        let display = Screen::from_wire(display).ok_or(CallError::NotFound)?;
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.display == display)
        {
            return Ok(());
        }
        let pixel_size = capture::display_pixel_size(display.native).ok_or(CallError::NotFound)?;
        let config = prepared_config(&self.caps, pixel_size, capture::display_color(display.native))
            .ok_or(CallError::Unsupported)?;
        self.open(display, config)?;
        Ok(())
    }

    fn start(
        &mut self,
        request: StreamRequest,
        sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        let display = Screen::from_wire(request.display).ok_or(CallError::NotFound)?;
        let config = requested_config(&request, capture::display_color(display.native));
        let reusable = self
            .session
            .as_ref()
            .is_some_and(|session| session.serves(display, &config));
        let session = match self.session.as_mut() {
            Some(session) if reusable => session,
            _ => self.open(display, config)?,
        };
        session.set_bitrate(request.bitrate);
        session.set_fps(request.fps)?;
        let sink: Arc<dyn StreamSink> = Arc::from(sink);
        let scale = backing_scale(display.native);
        session.cursor = Some(CursorWatch::start(display, scale, Arc::clone(&sink))?);
        let format = session.driver.start(request.epoch, sink)?;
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
        if let Some(session) = &mut self.session
            && let Err(error) = session.set_fps(fps)
        {
            tracing::warn!(%error, fps, "could not change the capture rate");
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

impl ScreenStreamBackend {
    fn send(&self, message: Message) {
        if let Some(session) = &self.session {
            session.driver.send(message);
        }
    }
}

fn prepared_config(
    caps: &CodecCaps,
    pixel_size: openremote_media::Size,
    color: ColorSpace,
) -> Option<EncoderConfig> {
    let cap = caps.encode.iter().find(|cap| pixel_size.fits_within(cap.max))?;
    Some(EncoderConfig {
        codec: cap.codec,
        chroma: cap.chroma,
        bit_depth: cap.bit_depth,
        size: pixel_size,
        fps: PREPARED_FPS.min(cap.max_fps),
        bitrate: PREPARED_BITRATE,
        color,
    })
}

const fn requested_config(request: &StreamRequest, color: ColorSpace) -> EncoderConfig {
    EncoderConfig {
        codec: request.codec,
        chroma: request.chroma,
        bit_depth: request.bit_depth,
        size: request.pixel_size,
        fps: request.fps,
        bitrate: request.bitrate,
        color,
    }
}

fn backing_scale(display: u32) -> f64 {
    let points = CGDisplayBounds(display).size.width;
    match capture::display_pixel_size(display) {
        Some(pixels) if points > 0.0 => f64::from(pixels.w) / points,
        _ => 1.0,
    }
}

impl Session {
    fn open(display: Screen, config: EncoderConfig) -> Result<Self, AppleError> {
        let driver = Driver::spawn(config)?;
        let captured = driver.sender.clone();
        let settings = CaptureSettings {
            size: config.size,
            fps: config.fps,
            color: config.color,
        };
        let capture = ScreenCapture::start(
            display.native,
            settings,
            Box::new(move |event| {
                let message = match event {
                    CaptureEvent::Frame(capture) => Message::Captured(capture),
                    CaptureEvent::Stopped => Message::CaptureStopped,
                };
                let _ = captured.send(message);
            }),
        )?;
        Ok(Self {
            display,
            config,
            cursor: None,
            capture: Some(capture),
            driver,
        })
    }

    fn serves(&self, display: Screen, config: &EncoderConfig) -> bool {
        self.display == display
            && self.config.codec == config.codec
            && self.config.chroma == config.chroma
            && self.config.bit_depth == config.bit_depth
            && self.config.size == config.size
            && self.config.color == config.color
    }

    fn set_bitrate(&mut self, bps: u32) {
        self.config.bitrate = bps;
        self.driver.send(Message::Bitrate(bps));
    }

    fn set_fps(&mut self, fps: u32) -> Result<(), AppleError> {
        if self.config.fps == fps {
            return Ok(());
        }
        self.config.fps = fps;
        self.driver.send(Message::Fps(fps));
        self.capture
            .as_ref()
            .map_or(Ok(()), |capture| capture.set_fps(fps))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cursor = None;
        self.capture = None;
        self.driver.send(Message::Quit);
        if let Some(thread) = self.driver.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Driver {
    fn spawn(config: EncoderConfig) -> Result<Self, AppleError> {
        let (sender, receiver) = mpsc::channel();
        let (ready, opened) = mpsc::channel();
        let loopback = sender.clone();
        let thread = system::spawn_interactive("openremote-encode", move || {
            match EncodeLoop::open(config, loopback) {
                Ok(encode) => {
                    let _ = ready.send(Ok(()));
                    encode.run(&receiver);
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            }
        })
        .map_err(|_| AppleError::Unavailable("encode thread"))?;
        let driver = Self {
            sender,
            thread: Some(thread),
        };
        opened
            .recv()
            .map_err(|_| AppleError::Unavailable("encode thread"))??;
        Ok(driver)
    }

    fn send(&self, message: Message) {
        let _ = self.sender.send(message);
    }

    fn start(&self, epoch: u16, sink: Arc<dyn StreamSink>) -> Result<SpsFormat, AppleError> {
        let (reply, first_keyframe) = mpsc::channel();
        self.send(Message::Start { epoch, sink, reply });
        first_keyframe
            .recv_timeout(START_WAIT)
            .map_err(|_| AppleError::TimedOut("first keyframe"))?
    }
}

impl EncodeLoop {
    fn open(config: EncoderConfig, sender: mpsc::Sender<Message>) -> Result<Self, AppleError> {
        let encoder = Encoder::new(&config)?;
        let (tiles, jobs) = mpsc::channel();
        system::spawn_interactive("openremote-tiles", move || capture_tiles(&jobs))
            .map_err(|_| AppleError::Unavailable("tile thread"))?;
        Ok(Self {
            encoder,
            config,
            schedule: EncodeSchedule::new(ENCODES_IN_FLIGHT),
            streaming: None,
            last_encoded: None,
            sender,
            tiles,
        })
    }

    fn run(mut self, messages: &mpsc::Receiver<Message>) {
        for message in messages {
            match message {
                Message::Quit => return,
                Message::Captured(capture) => self.schedule(Event::Captured(capture)),
                Message::Hold(on) => self.schedule(Event::Hold(on)),
                Message::Keyframe => self.schedule(Event::KeyframeRequested),
                Message::Start { epoch, sink, reply } => {
                    self.streaming = Some(Streaming {
                        epoch,
                        sink,
                        reply: Some(reply),
                        failed: false,
                    });
                    self.schedule(Event::Started {
                        frame: self.config.size,
                    });
                }
                Message::Encoded {
                    frame,
                    capture_us,
                    ready_us,
                    result,
                } => {
                    self.schedule(Event::Encoded);
                    self.deliver(frame, capture_us, ready_us, result);
                }
                Message::Bitrate(bps) => log_failure(self.encoder.set_bitrate(bps), "bitrate"),
                Message::Fps(fps) => log_failure(self.encoder.set_fps(fps), "frame rate"),
                Message::Tiles(rects) => self.capture_tiles(rects),
                Message::CaptureStopped => {
                    self.fail(BackendFailure::CaptureLost, AppleError::Unavailable("capture"));
                }
            }
        }
    }

    fn schedule(&mut self, event: Event<SendablePixelBuffer>) {
        if let Some(encode) = self.schedule.handle(event) {
            self.encode(&encode);
        }
    }

    fn encode(&mut self, encode: &Encode<SendablePixelBuffer>) {
        if let Some(streaming) = &self.streaming {
            streaming.sink.dirty(encode.frame, &encode.dirty);
        }
        self.last_encoded = Some((encode.frame, encode.image.clone()));
        let (frame, capture_us) = (encode.frame, encode.capture_us);
        let done = self.sender.clone();
        let submitted = self.encoder.encode(
            encode.image.buffer(),
            encode.presentation_us,
            encode.keyframe,
            move |result| {
                let ready_us = system::monotonic_us();
                let _ = done.send(Message::Encoded {
                    frame,
                    capture_us,
                    ready_us,
                    result,
                });
            },
        );
        if let Err(error) = submitted {
            let _ = self.sender.send(Message::Encoded {
                frame,
                capture_us,
                ready_us: 0,
                result: Err(error),
            });
        }
    }

    fn deliver(&mut self, frame: u32, capture_us: u64, ready_us: u64, result: EncodeResult) {
        let sample = match result {
            Ok(Some(sample)) => sample,
            Ok(None) => return,
            Err(error) => return self.fail(BackendFailure::EncoderLost, error),
        };
        let Some(streaming) = &mut self.streaming else {
            return;
        };
        if let Some(reply) = streaming.reply.take() {
            let _ = reply.send(sample.format.ok_or(AppleError::Bitstream));
        }
        streaming.sink.frame(EncodedFrame {
            epoch: streaming.epoch,
            frame,
            keyframe: sample.keyframe,
            ltr: false,
            capture_us,
            ready_us,
            data: Bytes::from(sample.annexb),
        });
    }

    fn fail(&mut self, failure: BackendFailure, error: AppleError) {
        let Some(streaming) = &mut self.streaming else {
            return;
        };
        if let Some(reply) = streaming.reply.take() {
            let _ = reply.send(Err(error));
        }
        if !std::mem::replace(&mut streaming.failed, true) {
            streaming.sink.failed(failure);
        }
    }

    fn capture_tiles(&self, rects: Vec<Rect>) {
        if let (Some(streaming), Some((frame, image))) = (&self.streaming, &self.last_encoded) {
            let job = TileJob {
                frame: *frame,
                image: image.clone(),
                rects,
                sink: Arc::clone(&streaming.sink),
            };
            let _ = self.tiles.send(job);
        }
    }
}

fn capture_tiles(jobs: &mpsc::Receiver<TileJob>) {
    for job in jobs {
        let tiles = job
            .rects
            .iter()
            .filter_map(|rect| {
                let rgba = surface::read_rgba(&job.image, *rect).ok()?;
                let qoi = refine::encode(*rect, &rgba).ok()?;
                Some(RefineTile { rect: *rect, qoi })
            })
            .collect();
        job.sink.tiles(job.frame, tiles);
    }
}

fn log_failure(result: Result<(), AppleError>, setting: &'static str) {
    if let Err(error) = result {
        tracing::warn!(%error, setting, "could not change an encoder setting");
    }
}

#[cfg(test)]
mod tests;
