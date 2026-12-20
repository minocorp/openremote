use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

use openremote_media::{
    BackendFailure, Bytes, CursorPosition, CursorShape, EncodedFrame, Rect, StreamSink, bitstream::SpsFormat,
};

use super::{
    control::{Control, Encode, Work},
    readback::read_tiles,
};
use crate::{
    error::WindowsError,
    gpu::Gpu,
    host::{
        capture::{Captured, DisplayOutput, ScreenCapture},
        cursor::CursorTracker,
        encode::{CapturedFrame, EncoderConfig, VideoEncoder, ltr::LtrSchedule, open},
        visibility::CaptureVisibility,
    },
    win::{
        clock::monotonic_us,
        thread::{MediaTask, spawn_media},
    },
};

const CAPTURE_WAIT: Duration = Duration::from_millis(50);
const START_WAIT: Duration = Duration::from_secs(3);

type Started = mpsc::Sender<Result<SpsFormat, WindowsError>>;

#[derive(Clone)]
struct Output {
    sink: Arc<dyn StreamSink>,
    epoch: u16,
    generation: u64,
}

struct Shared {
    control: Mutex<Control<CapturedFrame>>,
    wake: Condvar,
    output: Mutex<Option<Output>>,
    started: Mutex<Option<Started>>,
    generation: AtomicU64,
    capturing: AtomicBool,
}

pub(super) struct Session {
    pub(super) display: u32,
    pub(super) config: EncoderConfig,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Session {
    pub(super) fn open(
        display: u32,
        config: EncoderConfig,
        visibility: CaptureVisibility,
    ) -> Result<Self, WindowsError> {
        let output = DisplayOutput::find(display)?;
        let gpu = Gpu::open(output.adapter.clone())?;
        let encoder = open(&gpu, &config)?;
        let shared = Arc::new(Shared {
            control: Mutex::new(Control::new(config.fps)),
            wake: Condvar::new(),
            output: Mutex::new(None),
            started: Mutex::new(None),
            generation: AtomicU64::new(0),
            capturing: AtomicBool::new(true),
        });
        lock(&shared.control).hold(true);
        let capture = spawn_capture(&gpu, output, config, visibility, Arc::clone(&shared))?;
        let encode = spawn_media("openremote-encode", MediaTask::Capture, {
            let shared = Arc::clone(&shared);
            move || encode_loop(encoder, &gpu, config, &shared)
        })?;
        Ok(Self {
            display,
            config,
            shared,
            threads: vec![capture, encode],
        })
    }

    pub(super) fn serves(&self, display: u32, config: &EncoderConfig) -> bool {
        self.display == display
            && self.config.codec == config.codec
            && self.config.chroma == config.chroma
            && self.config.bit_depth == config.bit_depth
            && self.config.size == config.size
            && self.config.color == config.color
            && self.config.ltr == config.ltr
    }

    pub(super) fn start(&self, epoch: u16, sink: Box<dyn StreamSink>) -> Result<SpsFormat, WindowsError> {
        let (reply, first_keyframe) = mpsc::channel();
        *lock(&self.shared.started) = Some(reply);
        let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        *lock(&self.shared.output) = Some(Output {
            sink: Arc::from(sink),
            epoch,
            generation,
        });
        self.control(|control| {
            control.hold(false);
            control.request_keyframe();
        });
        first_keyframe
            .recv_timeout(START_WAIT)
            .map_err(|_| WindowsError::TimedOut("the first keyframe"))?
    }

    pub(super) fn set_bitrate(&mut self, bps: u32) {
        self.config.bitrate = bps;
        self.control(|control| control.set_bitrate(bps));
    }

    pub(super) fn set_fps(&mut self, fps: u32) {
        if self.config.fps != fps {
            self.config.fps = fps;
            self.control(|control| control.set_fps(fps));
        }
    }

    pub(super) fn control(&self, change: impl FnOnce(&mut Control<CapturedFrame>)) {
        change(&mut lock(&self.shared.control));
        self.shared.wake.notify_all();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.capturing.store(false, Ordering::Release);
        self.control(Control::stop);
        for thread in self.threads.drain(..) {
            thread.join().ok();
        }
    }
}

impl Shared {
    fn output(&self) -> Option<Output> {
        lock(&self.output).clone()
    }

    fn captured(&self, frame: CapturedFrame, dirty: &[Rect]) {
        lock(&self.control).captured(frame, dirty);
        self.wake.notify_all();
    }

    fn next_work(&self) -> Work<CapturedFrame> {
        let mut control = lock(&self.control);
        loop {
            control = match control.next(monotonic_us()) {
                Work::Wait(None) => self.wake.wait(control).unwrap_or_else(PoisonError::into_inner),
                Work::Wait(Some(due_us)) => {
                    let pause = Duration::from_micros(due_us.saturating_sub(monotonic_us()));
                    self.wake
                        .wait_timeout(control, pause)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                work => return work,
            };
        }
    }

    fn latest(&self) -> Option<CapturedFrame> {
        lock(&self.control).latest().cloned()
    }

    fn report_start(&self, outcome: Result<SpsFormat, WindowsError>) {
        if let Some(reply) = lock(&self.started).take() {
            reply.send(outcome).ok();
        }
    }

    fn fail(&self, failure: BackendFailure, error: &WindowsError) {
        tracing::warn!(%error, ?failure, "the stream backend stopped");
        self.report_start(Err(error.clone()));
        if let Some(output) = self.output() {
            output.sink.failed(failure);
        }
    }
}

fn spawn_capture(
    gpu: &Gpu,
    output: DisplayOutput,
    config: EncoderConfig,
    visibility: CaptureVisibility,
    shared: Arc<Shared>,
) -> Result<JoinHandle<()>, WindowsError> {
    let gpu = gpu.clone();
    let (ready, opened) = mpsc::channel();
    let thread = spawn_media(
        "openremote-capture",
        MediaTask::Capture,
        move || match ScreenCapture::open(&gpu, output, config.size, visibility) {
            Ok(capture) => {
                ready.send(Ok(())).ok();
                capture_loop(capture, &shared);
            }
            Err(error) => {
                ready.send(Err(error)).ok();
            }
        },
    )?;
    opened
        .recv()
        .map_err(|_| WindowsError::Unavailable("the capture thread"))??;
    Ok(thread)
}

fn capture_loop(mut capture: ScreenCapture, shared: &Shared) {
    let mut cursor = CursorRelay::default();
    while shared.capturing.load(Ordering::Acquire) {
        match capture.next(CAPTURE_WAIT) {
            Ok(captured) => {
                cursor.relay(shared.output(), &captured);
                if let Some(frame) = captured.frame {
                    shared.captured(frame, &captured.dirty);
                }
            }
            Err(error) => {
                shared.fail(BackendFailure::CaptureLost, &error);
                return;
            }
        }
    }
    tracing::debug!(display = capture.display(), "capture stopped");
}

#[derive(Default)]
struct CursorRelay {
    tracker: CursorTracker,
    shape: Option<CursorShape>,
    position: Option<CursorPosition>,
    generation: u64,
}

impl CursorRelay {
    fn relay(&mut self, output: Option<Output>, captured: &Captured) {
        if captured.shape.is_some() {
            self.shape.clone_from(&captured.shape);
        }
        if captured.position.is_some() {
            self.position = captured.position;
        }
        let Some(output) = output else {
            return;
        };
        if output.generation != self.generation {
            self.generation = output.generation;
            self.tracker.forget();
        }
        if let Some(shape) = &self.shape
            && self.tracker.shape_changed(shape.id)
        {
            output.sink.cursor_shape(shape.clone());
        }
        if let Some(position) = self.position
            && self.tracker.moved(position)
        {
            output.sink.cursor_position(position);
        }
    }
}

struct Encoding {
    encoder: Box<dyn VideoEncoder>,
    config: EncoderConfig,
    ltr: LtrSchedule,
    next_frame: u32,
    generation: u64,
}

fn encode_loop(encoder: Box<dyn VideoEncoder>, gpu: &Gpu, config: EncoderConfig, shared: &Shared) {
    let mut encoding = Encoding {
        encoder,
        config,
        ltr: LtrSchedule::new(config.ltr, config.fps),
        next_frame: 0,
        generation: 0,
    };
    loop {
        match shared.next_work() {
            Work::Stop => return,
            Work::Reconfigure { bitrate, fps } => encoding.reconfigure(bitrate, fps),
            Work::Tiles(rects) => encoding.tiles(gpu, shared, &rects),
            Work::Encode(encode) => {
                if let Err(error) = encoding.encode(shared, encode) {
                    shared.fail(BackendFailure::EncoderLost, &error);
                    return;
                }
            }
            Work::Wait(_) => {}
        }
    }
}

impl Encoding {
    fn reconfigure(&mut self, bitrate: Option<u32>, fps: Option<u32>) {
        if let Some(bps) = bitrate {
            self.encoder.set_bitrate(bps);
        }
        if let Some(fps) = fps {
            self.encoder.set_fps(fps);
            self.ltr.set_fps(fps);
        }
    }

    fn tiles(&self, gpu: &Gpu, shared: &Shared, rects: &[Rect]) {
        let (Some(output), Some(latest), Some(frame)) =
            (shared.output(), shared.latest(), self.next_frame.checked_sub(1))
        else {
            return;
        };
        output.sink.tiles(frame, read_tiles(gpu, &latest.texture, rects));
    }

    fn encode(&mut self, shared: &Shared, encode: Encode<CapturedFrame>) -> Result<(), WindowsError> {
        let Some(output) = shared.output() else {
            return Ok(());
        };
        if output.generation != self.generation {
            self.generation = output.generation;
            self.next_frame = 0;
        }
        let number = self.next_frame;
        let plan = self
            .ltr
            .plan(number, encode.keyframe || number == 0, encode.recover_from);
        let mut frame = encode.frame;
        frame.dirty.clone_from(&encode.dirty);
        let data = self.encoder.encode(&frame, plan)?;
        if plan.keyframe {
            shared.report_start(
                SpsFormat::find_in_annexb(self.config.codec, &data).ok_or(WindowsError::Bitstream),
            );
        }
        if !encode.dirty.is_empty() {
            output.sink.dirty(number, &encode.dirty);
        }
        output.sink.frame(EncodedFrame {
            epoch: output.epoch,
            frame: number,
            keyframe: plan.keyframe,
            ltr: plan.is_long_term(),
            capture_us: frame.capture_us,
            ready_us: monotonic_us(),
            data: Bytes::from(data),
        });
        self.next_frame = number.wrapping_add(1);
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
