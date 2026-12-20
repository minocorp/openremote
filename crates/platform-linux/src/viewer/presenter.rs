use std::{
    mem,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use openremote_media::{
    Bytes, CallError, EncodedFrame, PresentStats, Presenter, PresenterSink, Rect, RefineTile, Size,
    StreamParams, Surface, refine,
};
use openremote_proto::StateMachine;

use super::{
    decode::{self, Action, Decoded, Decoder, Engine, Event, Recovery},
    gpu::Gpu,
    gtk::Handoff,
    layout,
    output::{Output, Presented},
    overlay::RefinedArea,
    planes,
    render::{Renderer, Target},
    stats::StatsWindow,
};
use crate::{clock::monotonic_us, error::LinuxError, image};

const THUMBNAIL_WAIT: Duration = Duration::from_secs(1);

enum Job {
    Configure(StreamParams),
    Frame(EncodedFrame),
    Refine(RefineTile),
    Invalidate(Vec<Rect>),
    Resize(Size, u32),
    Thumbnail(u32, mpsc::Sender<Option<Vec<u8>>>),
}

enum Op {
    Configure {
        video: Size,
        chroma: Size,
        bit_depth: u8,
    },
    Refine(Rect, Vec<u8>),
    Invalidate(Vec<Rect>),
    Resize(Size, u32),
    Thumbnail(u32, mpsc::Sender<Option<Vec<u8>>>),
}

pub(super) struct MediaPresenter {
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

#[derive(Default)]
struct Faults {
    failed: Mutex<Option<Engine>>,
}

impl Faults {
    fn report(&self, engine: Engine) {
        *self.failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(engine);
    }

    fn take(&self) -> Option<Engine> {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl MediaPresenter {
    pub(super) fn spawn(
        gpu: Arc<Gpu>,
        handoff: Handoff,
        modifiers: Vec<u64>,
        surface: Surface,
        sink: Arc<dyn PresenterSink>,
    ) -> Result<Self, LinuxError> {
        let mailbox = Arc::new(Mailbox::default());
        let meter = Arc::new(Meter::default());
        let faults = Arc::new(Faults::default());
        let (jobs, queue) = mpsc::channel();
        let wake_mailbox = Arc::clone(&mailbox);
        let output = Output::new(
            gpu.clone(),
            handoff,
            modifiers,
            Arc::new(move || wake_mailbox.wake()),
        );
        let screen = Screen::new(
            gpu.clone(),
            output,
            surface,
            Arc::clone(&faults),
            Arc::clone(&sink),
        );
        let present = {
            let (mailbox, meter) = (Arc::clone(&mailbox), Arc::clone(&meter));
            thread::Builder::new()
                .name("openremote-present".into())
                .spawn(move || {
                    crate::rtkit::raise_current_thread();
                    screen.run(&mailbox, &meter);
                })
        }
        .map_err(|_| LinuxError::Unavailable("a present thread"))?;
        let decode = {
            let meter = Arc::clone(&meter);
            thread::Builder::new()
                .name("openremote-decode".into())
                .spawn(move || {
                    crate::rtkit::raise_current_thread();
                    let decoding = Decoding {
                        recovery: Recovery::new(decode::engine_caps(&gpu)),
                        session: None,
                        gpu,
                        mailbox: &mailbox,
                        meter: &meter,
                        faults: &faults,
                        sink: &*sink,
                    };
                    decoding.run(&queue);
                })
        }
        .map_err(|_| LinuxError::Unavailable("a decode thread"))?;
        Ok(Self {
            jobs: Some(jobs),
            meter,
            decode: Some(decode),
            present: Some(present),
        })
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

impl Presenter for MediaPresenter {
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

impl Drop for MediaPresenter {
    fn drop(&mut self) {
        self.jobs = None;
        for thread in [self.decode.take(), self.present.take()].into_iter().flatten() {
            let _ = thread.join();
        }
    }
}

struct Decoding<'a> {
    recovery: Recovery,
    session: Option<Decoder>,
    gpu: Arc<Gpu>,
    mailbox: &'a Mailbox,
    meter: &'a Meter,
    faults: &'a Faults,
    sink: &'a dyn PresenterSink,
}

impl Decoding<'_> {
    fn run(mut self, queue: &mpsc::Receiver<Job>) {
        for job in queue {
            match job {
                Job::Configure(params) => {
                    self.mailbox.post(Op::Configure {
                        video: params.pixel_size,
                        chroma: planes::chroma_size(params.pixel_size, params.chroma),
                        bit_depth: params.bit_depth,
                    });
                    self.step(Event::Configure(params));
                }
                Job::Frame(frame) => {
                    let behind = self
                        .meter
                        .waiting
                        .fetch_sub(1, Ordering::Relaxed)
                        .saturating_sub(1);
                    self.meter.with(|window| window.backlog(behind));
                    if let Some(engine) = self.faults.take() {
                        self.step(Event::Failed(engine));
                    }
                    self.step(Event::Frame(frame));
                }
                Job::Refine(tile) => match refine::decode(tile.rect, &tile.qoi) {
                    Ok(rgba) => self.mailbox.post(Op::Refine(tile.rect, rgba)),
                    Err(error) => tracing::warn!(%error, "could not decode a refine tile"),
                },
                Job::Invalidate(rects) => self.mailbox.post(Op::Invalidate(rects)),
                Job::Resize(size, scale_milli) => self.mailbox.post(Op::Resize(size, scale_milli)),
                Job::Thumbnail(max_edge, reply) => self.mailbox.post(Op::Thumbnail(max_edge, reply)),
            }
        }
        self.mailbox.close();
    }

    fn step(&mut self, event: Event) {
        let mut actions = Vec::new();
        self.recovery.handle(monotonic_us(), event, &mut actions);
        while !actions.is_empty() {
            for action in mem::take(&mut actions) {
                if let Err(failure) = self.perform(action) {
                    self.recovery.handle(monotonic_us(), failure, &mut actions);
                    break;
                }
            }
        }
    }

    fn perform(&mut self, action: Action) -> Result<(), Event> {
        match action {
            Action::Open(engine, params) => {
                self.session = None;
                tracing::info!(?engine, "opening a decoder");
                match Decoder::open(engine, params.codec, Some(&self.gpu)) {
                    Ok(decoder) => self.session = Some(decoder),
                    Err(error) => {
                        tracing::warn!(%error, ?engine, "could not open a decoder");
                        return Err(Event::Unopened(engine));
                    }
                }
                Ok(())
            }
            Action::Decode(frame) => self.decode(&frame).map_err(Event::Failed),
            Action::Replay(frames) => self.replay(&frames).map_err(Event::Failed),
            Action::RequestKeyframe => {
                self.sink.request_keyframe();
                Ok(())
            }
            Action::GiveUp => {
                self.sink.failed(CallError::Unsupported);
                Ok(())
            }
        }
    }

    fn decode(&mut self, frame: &EncodedFrame) -> Result<(), Engine> {
        let Some(session) = self.session.as_mut() else {
            return Ok(());
        };
        let started = monotonic_us();
        let outcome = session.decode(&frame.data);
        let finished = monotonic_us();
        match outcome {
            Ok(Some(decoded)) => {
                let replaced = self.mailbox.post_picture(decoded, finished);
                self.meter.with(|window| {
                    window.decoded(finished.saturating_sub(started));
                    if replaced {
                        window.superseded();
                    }
                });
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => {
                tracing::warn!(%error, frame = frame.frame, "could not decode a frame");
                Err(session.engine())
            }
        }
    }

    fn replay(&mut self, frames: &[EncodedFrame]) -> Result<(), Engine> {
        let Some(session) = self.session.as_mut() else {
            return Ok(());
        };
        tracing::info!(frames = frames.len(), "replaying since the last keyframe");
        let mut newest = None;
        for frame in frames {
            match session.decode(&frame.data) {
                Ok(Some(decoded)) => newest = Some(decoded),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%error, frame = frame.frame, "could not replay a frame");
                    return Err(session.engine());
                }
            }
        }
        if let Some(decoded) = newest {
            self.mailbox.post_picture(decoded, monotonic_us());
        }
        Ok(())
    }
}

#[derive(Default)]
struct Mailbox {
    inbox: Mutex<Inbox>,
    ready: Condvar,
}

#[derive(Default)]
struct Inbox {
    ops: Vec<Op>,
    picture: Option<(Decoded, u64)>,
    woken: bool,
    closed: bool,
}

impl Mailbox {
    fn post(&self, op: Op) {
        let mut inbox = self.lock();
        if matches!(op, Op::Configure { .. }) {
            inbox.picture = None;
        }
        inbox.ops.push(op);
        self.ready.notify_one();
    }

    fn post_picture(&self, picture: Decoded, decoded_at_us: u64) -> bool {
        let replaced = self.lock().picture.replace((picture, decoded_at_us)).is_some();
        self.ready.notify_one();
        replaced
    }

    fn wake(&self) {
        self.lock().woken = true;
        self.ready.notify_one();
    }

    fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_one();
    }

    fn take(&self) -> Option<Inbox> {
        let mut inbox = self.lock();
        while inbox.ops.is_empty() && inbox.picture.is_none() && !inbox.woken && !inbox.closed {
            inbox = self.ready.wait(inbox).unwrap_or_else(PoisonError::into_inner);
        }
        (!inbox.closed).then(|| mem::take(&mut *inbox))
    }

    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Screen {
    gpu: Arc<Gpu>,
    output: Output,
    surface: Size,
    scale_milli: u32,
    renderer: Option<Renderer>,
    area: RefinedArea,
    faults: Arc<Faults>,
    sink: Arc<dyn PresenterSink>,
    has_picture: bool,
    unshown: bool,
    dirty: bool,
}

impl Screen {
    fn new(
        gpu: Arc<Gpu>,
        output: Output,
        surface: Surface,
        faults: Arc<Faults>,
        sink: Arc<dyn PresenterSink>,
    ) -> Self {
        Self {
            gpu,
            output,
            surface: surface.size,
            scale_milli: surface.scale_milli,
            renderer: None,
            area: RefinedArea::default(),
            faults,
            sink,
            has_picture: false,
            unshown: false,
            dirty: false,
        }
    }

    fn run(mut self, mailbox: &Mailbox, meter: &Meter) {
        while let Some(inbox) = mailbox.take() {
            let mut thumbnails = Vec::new();
            for op in inbox.ops {
                match op {
                    Op::Thumbnail(max_edge, reply) => thumbnails.push((max_edge, reply)),
                    op => self.apply(op),
                }
            }
            let mut decoded_at = None;
            if let Some((decoded, at)) = inbox.picture
                && self.upload(&decoded)
            {
                if self.unshown {
                    meter.with(StatsWindow::superseded);
                }
                self.unshown = true;
                decoded_at = Some(at);
            }
            if self.dirty
                && self.draw()
                && let Some(at) = decoded_at
            {
                let waited = monotonic_us().saturating_sub(at);
                meter.with(|window| window.shown(waited));
            }
            for (max_edge, reply) in thumbnails {
                let _ = reply.send(self.thumbnail(max_edge));
            }
        }
    }

    fn upload(&mut self, decoded: &Decoded) -> bool {
        let Some(renderer) = &mut self.renderer else {
            return false;
        };
        match renderer.upload(decoded) {
            Ok(()) => {
                self.has_picture = true;
                self.dirty = true;
                true
            }
            Err(error) => {
                tracing::warn!(%error, "could not upload a decoded picture");
                if let Some(engine) = decoded.engine() {
                    self.faults.report(engine);
                }
                false
            }
        }
    }

    fn apply(&mut self, op: Op) {
        match op {
            Op::Configure {
                video,
                chroma,
                bit_depth,
            } => {
                self.renderer = match Renderer::new(&self.gpu, video, chroma, bit_depth) {
                    Ok(renderer) => Some(renderer),
                    Err(error) => {
                        tracing::warn!(%error, "could not prepare the renderer");
                        self.sink.failed(error.into());
                        None
                    }
                };
                self.area = RefinedArea::new(video);
                self.has_picture = false;
                self.unshown = false;
            }
            Op::Refine(rect, mut rgba) => {
                if let Some(renderer) = &mut self.renderer
                    && self.area.refine(rect)
                {
                    make_opaque(&mut rgba);
                    match renderer.upload_overlay(rect, &rgba) {
                        Ok(()) => self.dirty = true,
                        Err(error) => tracing::warn!(%error, "could not upload a refine tile"),
                    }
                }
            }
            Op::Invalidate(rects) => {
                let cleared: Vec<Rect> = rects
                    .into_iter()
                    .flat_map(|rect| self.area.invalidate(rect))
                    .collect();
                if let Some(renderer) = &mut self.renderer {
                    for rect in cleared {
                        match renderer.clear_overlay(rect) {
                            Ok(()) => self.dirty = true,
                            Err(error) => tracing::warn!(%error, "could not clear a refined area"),
                        }
                    }
                }
            }
            Op::Resize(size, scale_milli) => {
                self.surface = size;
                self.scale_milli = scale_milli;
                self.dirty = true;
            }
            Op::Thumbnail(..) => {}
        }
    }

    fn draw(&mut self) -> bool {
        let size = layout::drawable(self.surface, self.scale_milli);
        let Some(renderer) = &mut self.renderer else {
            return false;
        };
        if size.area() == 0 || !self.has_picture {
            return false;
        }
        match self.output.present(renderer, size) {
            Ok(Presented::Shown) => {
                self.unshown = false;
                self.dirty = false;
                true
            }
            Ok(Presented::Waiting) => false,
            Err(error) => {
                tracing::warn!(%error, "could not draw a frame");
                self.dirty = false;
                false
            }
        }
    }

    fn thumbnail(&mut self, max_edge: u32) -> Option<Vec<u8>> {
        let renderer = self.renderer.as_mut()?;
        if !self.has_picture {
            return None;
        }
        let size = layout::thumbnail(renderer.video(), max_edge);
        let target = Target::offscreen(&self.gpu, size).ok()?;
        renderer.draw(&target).ok()?;
        let rgba = renderer.read_back(&target).ok()?;
        image::png_from_rgba(size.w, size.h, &rgba)
    }
}

fn make_opaque(rgba: &mut [u8]) {
    for alpha in rgba.iter_mut().skip(3).step_by(4) {
        *alpha = u8::MAX;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::planes::Picture;

    #[test]
    fn refine_tiles_become_fully_opaque() {
        let mut rgba = [1, 2, 3, 0, 4, 5, 6, 77];
        make_opaque(&mut rgba);
        assert_eq!(rgba, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    fn picture(luma: u8) -> Decoded {
        Decoded::Memory(Picture {
            size: Size::new(1, 1),
            chroma_size: Size::new(1, 1),
            bit_depth: 8,
            luma: vec![luma],
            chroma: vec![0, 0],
        })
    }

    #[test]
    fn a_decoded_picture_waiting_for_the_screen_is_replaced_by_a_newer_one() {
        let mailbox = Mailbox::default();
        assert!(!mailbox.post_picture(picture(1), 10));
        assert!(mailbox.post_picture(picture(2), 20));
        let inbox = mailbox.take().unwrap();
        let Some((Decoded::Memory(newest), at)) = inbox.picture else {
            panic!("no picture arrived");
        };
        assert_eq!((newest.luma, at), (vec![2], 20));
    }

    #[test]
    fn a_hardware_fault_is_reported_once() {
        let faults = Faults::default();
        faults.report(Engine::Vaapi);
        assert_eq!(faults.take(), Some(Engine::Vaapi));
        assert_eq!(faults.take(), None);
    }

    #[test]
    fn configuring_drops_a_picture_of_the_old_stream() {
        let mailbox = Mailbox::default();
        mailbox.post_picture(picture(1), 1);
        mailbox.post(Op::Configure {
            video: Size::new(2, 2),
            chroma: Size::new(1, 1),
            bit_depth: 8,
        });
        assert!(mailbox.take().unwrap().picture.is_none());
    }

    #[test]
    fn a_released_ring_slot_wakes_the_present_thread_without_other_work() {
        let mailbox = Mailbox::default();
        mailbox.wake();
        let inbox = mailbox.take().unwrap();
        assert!(inbox.woken && inbox.ops.is_empty() && inbox.picture.is_none());
    }

    #[test]
    fn a_closed_mailbox_ends_the_present_loop() {
        let mailbox = Mailbox::default();
        mailbox.close();
        assert!(mailbox.take().is_none());
    }
}
