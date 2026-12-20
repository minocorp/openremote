use std::{
    mem,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};

use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::{CFString, CGSize};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceDisplayP3, kCGColorSpaceSRGB};
use objc2_metal::{MTLDevice, MTLPixelFormat};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer, CATransaction};
use openremote_media::{
    Bytes, CallError, ColorSpace, EncodedFrame, KeyframeGate, PresentStats, Presenter, PresenterFactory,
    PresenterSink, Rect, RefineTile, Size, StreamParams, Surface, refine,
};

use crate::{
    decoder::Decoder,
    error::AppleError,
    layout,
    overlay::RefinedArea,
    pixels::{self, SendablePixelBuffer},
    render::{self, Pipeline, Renderer},
    stats::StatsWindow,
    system,
};

const THUMBNAIL_WAIT: Duration = Duration::from_secs(1);
const DRAWABLES: usize = 2;

#[derive(Debug, Clone)]
pub struct MetalPresenterFactory {
    pipeline: Pipeline,
}

impl MetalPresenterFactory {
    pub fn new() -> Result<Self, AppleError> {
        Ok(Self {
            pipeline: Pipeline::new()?,
        })
    }
}

impl PresenterFactory for MetalPresenterFactory {
    fn create(
        &self,
        surface: Surface,
        sink: Box<dyn PresenterSink>,
    ) -> Result<Box<dyn Presenter>, CallError> {
        let layer = ShellLayer::retain(surface.handle).ok_or(CallError::NotFound)?;
        Ok(Box::new(MetalPresenter::spawn(
            self.pipeline.clone(),
            layer,
            surface,
            Arc::from(sink),
        )?))
    }
}

enum Job {
    Configure(StreamParams),
    Frame(EncodedFrame),
    Refine(RefineTile),
    Invalidate(Vec<Rect>),
    Resize(Size, u32),
    Thumbnail(u32, mpsc::Sender<Option<Vec<u8>>>),
}

enum Op {
    Configure(Size, ColorSpace),
    Refine(Rect, Vec<u8>),
    Invalidate(Vec<Rect>),
    Resize(Size, u32),
    Thumbnail(u32, mpsc::Sender<Option<Vec<u8>>>),
}

struct MetalPresenter {
    jobs: Option<mpsc::Sender<Job>>,
    meter: Arc<Meter>,
    decode: Option<JoinHandle<()>>,
    present: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Meter {
    window: Mutex<StatsWindow>,
    waiting: AtomicUsize,
}

impl Meter {
    fn with<R>(&self, change: impl FnOnce(&mut StatsWindow) -> R) -> R {
        change(&mut self.window.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl MetalPresenter {
    fn spawn(
        pipeline: Pipeline,
        layer: ShellLayer,
        surface: Surface,
        sink: Arc<dyn PresenterSink>,
    ) -> Result<Self, AppleError> {
        let mailbox = Arc::new(Mailbox::default());
        let meter = Arc::new(Meter::default());
        let (jobs, queue) = mpsc::channel();
        let mut presenter = Self {
            jobs: Some(jobs),
            meter: Arc::clone(&meter),
            decode: None,
            present: None,
        };
        let present_mailbox = Arc::clone(&mailbox);
        let present_meter = Arc::clone(&meter);
        let present_sink = Arc::clone(&sink);
        presenter.present = Some(
            system::spawn_interactive("openremote-present", move || {
                Screen::new(pipeline, layer, surface, present_sink).run(&present_mailbox, &present_meter);
            })
            .map_err(|_| AppleError::Unavailable("present thread"))?,
        );
        let decode = system::spawn_interactive("openremote-decode", move || {
            decode_jobs(&queue, &mailbox, &meter, &*sink);
        });
        match decode {
            Ok(decode) => presenter.decode = Some(decode),
            Err(_) => return Err(AppleError::Unavailable("decode thread")),
        }
        Ok(presenter)
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

impl Presenter for MetalPresenter {
    fn configure(&mut self, params: &StreamParams) -> Result<(), CallError> {
        self.send(Job::Configure(*params));
        Ok(())
    }

    fn submit(&mut self, frame: EncodedFrame) {
        self.meter.waiting.fetch_add(1, Ordering::Relaxed);
        self.send(Job::Frame(frame));
    }

    fn refine(&mut self, tile: RefineTile) {
        self.send(Job::Refine(tile));
    }

    fn invalidate(&mut self, rects: &[Rect]) {
        self.send(Job::Invalidate(rects.to_vec()));
    }

    fn resize(&mut self, size: Size, scale_milli: u32) {
        self.send(Job::Resize(size, scale_milli));
    }

    fn thumbnail(&mut self, max_edge: u32) -> Option<Bytes> {
        let (reply, answer) = mpsc::channel();
        self.send(Job::Thumbnail(max_edge, reply));
        answer
            .recv_timeout(THUMBNAIL_WAIT)
            .ok()
            .flatten()
            .map(Bytes::from)
    }

    fn take_stats(&mut self) -> PresentStats {
        self.meter.with(StatsWindow::take)
    }
}

impl Drop for MetalPresenter {
    fn drop(&mut self) {
        self.jobs = None;
        for thread in [self.decode.take(), self.present.take()].into_iter().flatten() {
            let _ = thread.join();
        }
    }
}

struct Decoding {
    decoder: Decoder,
    gate: KeyframeGate,
}

impl Decoding {
    const fn new(params: &StreamParams) -> Self {
        Self {
            decoder: Decoder::new(params.codec, params.chroma, params.bit_depth),
            gate: KeyframeGate::new(),
        }
    }

    fn decode(&mut self, frame: &EncodedFrame, sink: &dyn PresenterSink) -> Option<SendablePixelBuffer> {
        if !self.gate.admit(frame.keyframe) {
            return None;
        }
        self.decoder.decode(&frame.data).unwrap_or_else(|error| {
            tracing::warn!(%error, frame = frame.frame, "could not decode a frame");
            self.decoder.reset();
            self.gate.failed().tell(sink, error.into());
            None
        })
    }
}

fn decode_jobs(queue: &mpsc::Receiver<Job>, mailbox: &Mailbox, meter: &Meter, sink: &dyn PresenterSink) {
    let mut decoding = None;
    for job in queue {
        match job {
            Job::Configure(params) => {
                decoding = Some(Decoding::new(&params));
                mailbox.post(Op::Configure(params.pixel_size, params.color));
            }
            Job::Frame(frame) => {
                let behind = meter.waiting.fetch_sub(1, Ordering::Relaxed).saturating_sub(1);
                meter.with(|window| window.backlog(behind));
                let started = system::monotonic_us();
                let output = decoding
                    .as_mut()
                    .and_then(|decoding| decoding.decode(&frame, sink));
                let finished = system::monotonic_us();
                if let Some(image) = output {
                    let replaced = mailbox.post_image(image, finished);
                    meter.with(|window| {
                        window.decoded(finished.saturating_sub(started));
                        if replaced {
                            window.superseded();
                        }
                    });
                }
            }
            Job::Refine(tile) => match refine::decode(tile.rect, &tile.qoi) {
                Ok(rgba) => mailbox.post(Op::Refine(tile.rect, rgba)),
                Err(error) => tracing::warn!(%error, "could not decode a refine tile"),
            },
            Job::Invalidate(rects) => mailbox.post(Op::Invalidate(rects)),
            Job::Resize(size, scale_milli) => mailbox.post(Op::Resize(size, scale_milli)),
            Job::Thumbnail(max_edge, reply) => mailbox.post(Op::Thumbnail(max_edge, reply)),
        }
    }
    mailbox.close();
}

#[derive(Default)]
struct Mailbox {
    inbox: Mutex<Inbox>,
    ready: Condvar,
}

#[derive(Default)]
struct Inbox {
    ops: Vec<Op>,
    image: Option<(SendablePixelBuffer, u64)>,
    closed: bool,
}

impl Mailbox {
    fn post(&self, op: Op) {
        let mut inbox = self.lock();
        if matches!(op, Op::Configure(..)) {
            inbox.image = None;
        }
        inbox.ops.push(op);
        self.ready.notify_one();
    }

    fn post_image(&self, image: SendablePixelBuffer, decoded_at_us: u64) -> bool {
        let replaced = self.lock().image.replace((image, decoded_at_us)).is_some();
        self.ready.notify_one();
        replaced
    }

    fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_one();
    }

    fn take(&self) -> Option<Inbox> {
        let mut inbox = self.lock();
        while inbox.ops.is_empty() && inbox.image.is_none() && !inbox.closed {
            inbox = self.ready.wait(inbox).unwrap_or_else(PoisonError::into_inner);
        }
        (!inbox.closed).then(|| mem::take(&mut *inbox))
    }

    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Screen {
    pipeline: Pipeline,
    layer: ShellLayer,
    sink: Arc<dyn PresenterSink>,
    surface: Size,
    scale_milli: u32,
    renderer: Option<Renderer>,
    area: RefinedArea,
    last: Option<SendablePixelBuffer>,
}

impl Screen {
    fn new(pipeline: Pipeline, layer: ShellLayer, surface: Surface, sink: Arc<dyn PresenterSink>) -> Self {
        Self {
            pipeline,
            layer,
            sink,
            surface: surface.size,
            scale_milli: surface.scale_milli,
            renderer: None,
            area: RefinedArea::default(),
            last: None,
        }
    }

    fn run(mut self, mailbox: &Mailbox, meter: &Meter) {
        self.layer.prepare(self.pipeline.device());
        self.layer.resize(self.surface, self.scale_milli);
        while let Some(inbox) = mailbox.take() {
            let mut redraw = false;
            let mut fresh = None;
            let mut thumbnails = Vec::new();
            for op in inbox.ops {
                match op {
                    Op::Thumbnail(max_edge, reply) => thumbnails.push((max_edge, reply)),
                    op => redraw |= self.apply(op),
                }
            }
            if let Some((image, decoded_at_us)) = inbox.image {
                self.last = Some(image);
                fresh = Some(decoded_at_us);
                redraw = true;
            }
            if redraw
                && self.draw()
                && let Some(decoded_at_us) = fresh
            {
                let waited = system::monotonic_us().saturating_sub(decoded_at_us);
                meter.with(|window| window.shown(waited));
            }
            for (max_edge, reply) in thumbnails {
                let _ = reply.send(self.thumbnail(max_edge));
            }
        }
    }

    fn apply(&mut self, op: Op) -> bool {
        match op {
            Op::Configure(video, color) => {
                self.renderer = Renderer::new(self.pipeline.clone(), video)
                    .inspect_err(|error| {
                        tracing::warn!(%error, "could not prepare the renderer");
                        self.sink.failed(error.clone().into());
                    })
                    .ok();
                self.area = RefinedArea::new(video);
                self.last = None;
                self.layer.set_color(color);
                false
            }
            Op::Refine(rect, mut rgba) => match &self.renderer {
                Some(renderer) if self.area.refine(rect) => {
                    renderer.upload_overlay(rect, &mut rgba);
                    true
                }
                _ => false,
            },
            Op::Invalidate(rects) => {
                let cleared: Vec<Rect> = rects
                    .into_iter()
                    .flat_map(|rect| self.area.invalidate(rect))
                    .collect();
                if let Some(renderer) = &self.renderer {
                    for rect in &cleared {
                        renderer.clear_overlay(*rect);
                    }
                }
                !cleared.is_empty()
            }
            Op::Resize(size, scale_milli) => {
                self.surface = size;
                self.scale_milli = scale_milli;
                self.layer.resize(size, scale_milli);
                true
            }
            Op::Thumbnail(..) => false,
        }
    }

    fn draw(&self) -> bool {
        let (Some(renderer), Some(image)) = (&self.renderer, &self.last) else {
            return false;
        };
        if image.size() != renderer.video() {
            return false;
        }
        let Some(drawable) = self.layer.next_drawable() else {
            return false;
        };
        match renderer.draw(image, &drawable.texture()) {
            Ok(frame) => {
                let sink = Arc::clone(&self.sink);
                frame.present(ProtocolObject::from_ref(&*drawable), move |error| {
                    sink.failed(error.into());
                });
                true
            }
            Err(error) => {
                tracing::warn!(%error, "could not draw a frame");
                false
            }
        }
    }

    fn thumbnail(&self, max_edge: u32) -> Option<Vec<u8>> {
        let (renderer, image) = (self.renderer.as_ref()?, self.last.as_ref()?);
        let size = layout::thumbnail(renderer.video(), max_edge);
        let target = renderer.offscreen_target(size).ok()?;
        renderer.draw(image, &target).ok()?.finish();
        let bgra = render::read_bgra(&target);
        let rgba = pixels::bgra_to_rgba(&bgra, size.w as usize * 4, Rect::new(0, 0, size.w, size.h));
        pixels::encode_png(size, &rgba)
    }
}

struct ShellLayer(Retained<CAMetalLayer>);

unsafe impl Send for ShellLayer {}

impl ShellLayer {
    fn retain(handle: usize) -> Option<Self> {
        retain_layer_the_shell_keeps_alive(handle).map(Self)
    }

    fn prepare(&self, device: &ProtocolObject<dyn MTLDevice>) {
        in_transaction(|| {
            self.0.setDevice(Some(device));
            self.0.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
            self.0.setMaximumDrawableCount(DRAWABLES);
            self.0.setFramebufferOnly(true);
        });
    }

    fn resize(&self, logical: Size, scale_milli: u32) {
        let pixels = layout::drawable(logical, scale_milli);
        in_transaction(|| {
            self.0.setDrawableSize(CGSize {
                width: f64::from(pixels.w),
                height: f64::from(pixels.h),
            });
            self.0.setContentsScale(f64::from(scale_milli) / 1000.0);
        });
    }

    fn set_color(&self, color: ColorSpace) {
        let space = CGColorSpace::with_name(Some(color_space_name(color)));
        in_transaction(|| self.0.setColorspace(space.as_deref()));
    }

    fn next_drawable(&self) -> Option<Retained<ProtocolObject<dyn CAMetalDrawable>>> {
        self.0.nextDrawable()
    }
}

fn in_transaction(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}

fn retain_layer_the_shell_keeps_alive(handle: usize) -> Option<Retained<CAMetalLayer>> {
    unsafe { Retained::retain(handle as *mut CAMetalLayer) }
}

fn color_space_name(color: ColorSpace) -> &'static CFString {
    unsafe {
        match color {
            ColorSpace::Srgb => kCGColorSpaceSRGB,
            ColorSpace::DisplayP3 => kCGColorSpaceDisplayP3,
        }
    }
}

#[cfg(test)]
#[cfg(target_os = "macos")]
mod tests;
