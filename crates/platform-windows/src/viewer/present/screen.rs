use std::{
    collections::VecDeque,
    mem,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, Sender, TryRecvError},
    },
    time::Instant,
};

use openremote_media::{
    ColorSpace, EncodedFrame, KeyframeGate, PresenterSink, Rect, RefineTile, Size, StreamParams, refine,
};
use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_STATE_PRESENT, ID3D12Device, ID3D12Resource};

use crate::{
    error::WindowsError,
    viewer::{
        decode::{DecodedPicture, VideoDecoder},
        present::{
            layout,
            overlay::{OverlayChange, opaque},
            refined::RefinedArea,
            renderer::{Renderer, Scene, Target},
            signals,
            stats::Meter,
            swap_chain::SwapChain,
        },
    },
    win::handle::OwnedHandle,
};

#[derive(Debug)]
pub(crate) enum Job {
    Configure(StreamParams, Sender<Result<(), WindowsError>>),
    Frame(EncodedFrame),
    Refine(RefineTile),
    Invalidate(Vec<Rect>),
    Resize(Size, u32),
    Thumbnail(u32, Sender<Option<Vec<u8>>>),
}

pub(crate) struct Parts {
    pub(crate) device: ID3D12Device,
    pub(crate) renderer: Renderer,
    pub(crate) swap_chain: SwapChain,
    pub(crate) buffers: Vec<ID3D12Resource>,
    pub(crate) meter: Arc<Mutex<Meter>>,
    pub(crate) sink: Arc<dyn PresenterSink>,
}

#[derive(Debug, Clone, Copy)]
enum Wake {
    Vsync,
    Decoded,
    Jobs,
}

struct Screen {
    device: ID3D12Device,
    renderer: Renderer,
    swap_chain: SwapChain,
    buffers: Vec<ID3D12Resource>,
    meter: Arc<Mutex<Meter>>,
    sink: Arc<dyn PresenterSink>,
    lost: bool,
    decoded: OwnedHandle,
    stream: Option<Stream>,
}

#[derive(Debug)]
struct Stream {
    decoder: VideoDecoder,
    gate: KeyframeGate,
    video: Size,
    color: ColorSpace,
    area: RefinedArea,
    changes: Vec<OverlayChange>,
    decoding: VecDeque<Decoding>,
    ready: Option<Ready>,
    last: Option<DecodedPicture>,
    redraw: bool,
}

#[derive(Debug)]
struct Decoding {
    picture: DecodedPicture,
    started: Instant,
}

#[derive(Debug)]
struct Ready {
    picture: DecodedPicture,
    at: Instant,
}

pub(crate) fn run(parts: Parts, jobs: &Receiver<Job>, wake: &OwnedHandle) {
    let decoded = match signals::event() {
        Ok(decoded) => decoded,
        Err(error) => {
            tracing::warn!(%error, "the present thread could not start");
            return;
        }
    };
    let mut screen = Screen {
        device: parts.device,
        renderer: parts.renderer,
        swap_chain: parts.swap_chain,
        buffers: parts.buffers,
        meter: parts.meter,
        sink: parts.sink,
        lost: false,
        decoded,
        stream: None,
    };
    while let Some(wake) = screen.next_wake(wake) {
        match wake {
            Wake::Vsync => screen.show(),
            Wake::Decoded => screen.collect(),
            Wake::Jobs => {
                if !screen.serve(jobs) {
                    break;
                }
            }
        }
    }
    if let Err(error) = screen.renderer.idle() {
        tracing::warn!(%error, "the GPU did not finish before the presenter closed");
    }
}

impl Screen {
    fn next_wake(&self, wake: &OwnedHandle) -> Option<Wake> {
        let mut waits = Vec::with_capacity(3);
        if self.wants_draw() {
            waits.push((Wake::Vsync, self.swap_chain.waitable()));
        }
        if self
            .stream
            .as_ref()
            .is_some_and(|stream| !stream.decoding.is_empty())
        {
            waits.push((Wake::Decoded, self.decoded.get()));
        }
        waits.push((Wake::Jobs, wake.get()));
        let handles: Vec<_> = waits.iter().map(|(_, handle)| *handle).collect();
        let index = signals::wait_any(&handles)?;
        waits.get(index).map(|(kind, _)| *kind)
    }

    fn wants_draw(&self) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|stream| stream.ready.is_some() || (stream.redraw && stream.last.is_some()))
    }

    fn serve(&mut self, jobs: &Receiver<Job>) -> bool {
        let mut batch = Vec::new();
        loop {
            match jobs.try_recv() {
                Ok(job) => batch.push(job),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        let frames = batch.iter().filter(|job| matches!(job, Job::Frame(_))).count();
        if frames > 0 {
            let in_flight = self.stream.as_ref().map_or(0, |stream| stream.decoding.len());
            locked(&self.meter).backlog(frames + in_flight);
        }
        for job in batch {
            self.handle(job);
        }
        true
    }

    fn handle(&mut self, job: Job) {
        match job {
            Job::Configure(params, reply) => {
                let _ = reply.send(self.configure(&params));
            }
            Job::Frame(frame) => self.decode(&frame),
            Job::Refine(tile) => self.refine(&tile),
            Job::Invalidate(rects) => self.invalidate(&rects),
            Job::Resize(size, scale_milli) => {
                if let Err(error) = self.resize(size, scale_milli) {
                    tracing::warn!(%error, "could not resize the swap chain");
                    self.lose_if_gone(error);
                }
            }
            Job::Thumbnail(max_edge, reply) => {
                let _ = reply.send(self.thumbnail(max_edge));
            }
        }
    }

    fn configure(&mut self, params: &StreamParams) -> Result<(), WindowsError> {
        self.renderer.idle()?;
        self.stream = None;
        self.renderer.forget_overlay();
        let decoder = VideoDecoder::new(&self.device, params)?;
        self.stream = Some(Stream {
            decoder,
            gate: KeyframeGate::new(),
            video: params.pixel_size,
            color: params.color,
            area: RefinedArea::new(params.pixel_size),
            changes: Vec::new(),
            decoding: VecDeque::new(),
            ready: None,
            last: None,
            redraw: false,
        });
        Ok(())
    }

    fn decode(&mut self, frame: &EncodedFrame) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        if !stream.gate.admit(frame.keyframe) {
            return;
        }
        let started = Instant::now();
        match stream.decoder.decode(&frame.data) {
            Ok(Some(picture)) => {
                if let Err(error) =
                    signals::raise_on_completion(&picture.fence, picture.fence_value, &self.decoded)
                {
                    tracing::warn!(%error, "could not watch a decode finish");
                }
                stream.decoding.push_back(Decoding { picture, started });
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(%error, frame = frame.frame, "could not decode a frame");
                if error.device_lost() {
                    self.lose(error);
                } else {
                    stream.gate.failed().tell(&*self.sink, error.into());
                }
            }
        }
    }

    fn lose_if_gone(&mut self, error: WindowsError) {
        if error.device_lost() {
            self.lose(error);
        }
    }

    fn lose(&mut self, error: WindowsError) {
        self.stream = None;
        if !mem::replace(&mut self.lost, true) {
            self.sink.failed(error.into());
        }
    }

    fn collect(&mut self) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        let now = Instant::now();
        while stream
            .decoding
            .front()
            .is_some_and(|front| signals::reached(&front.picture.fence, front.picture.fence_value))
        {
            let Some(done) = stream.decoding.pop_front() else {
                break;
            };
            let mut meter = locked(&self.meter);
            meter.decoded(now.duration_since(done.started));
            let ready = Ready {
                picture: done.picture,
                at: now,
            };
            if stream.ready.replace(ready).is_some() {
                meter.superseded();
            }
        }
    }

    fn show(&mut self) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        let fresh = stream.ready.take();
        let Some(picture) = fresh
            .as_ref()
            .map(|ready| &ready.picture)
            .or(stream.last.as_ref())
        else {
            return;
        };
        let mut failures = Vec::new();
        let index = self.swap_chain.current();
        if let Some(buffer) = self.buffers.get(index as usize) {
            let target = Target {
                resource: buffer,
                slot: index,
                size: self.swap_chain.size(),
                resting: D3D12_RESOURCE_STATE_PRESENT,
                after: D3D12_RESOURCE_STATE_PRESENT,
            };
            let scene = Scene {
                picture,
                color: stream.color,
                changes: mem::take(&mut stream.changes),
            };
            match self.renderer.draw(&target, &scene) {
                Ok(value) => {
                    if let Err(error) = stream.decoder.wait_for(self.renderer.fence(), value) {
                        tracing::warn!(%error, "the decoder could not wait for the draw");
                        failures.push(error);
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "could not draw a frame");
                    failures.push(error);
                }
            }
        }
        if let Err(error) = self.swap_chain.present() {
            tracing::warn!(%error, "could not present a frame");
            failures.push(error);
        }
        stream.redraw = false;
        if let Some(fresh) = fresh {
            locked(&self.meter).shown(fresh.at.elapsed());
            stream.last = Some(fresh.picture);
        }
        for error in failures {
            self.lose_if_gone(error);
        }
    }

    fn refine(&mut self, tile: &RefineTile) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        match refine::decode(tile.rect, &tile.qoi) {
            Ok(mut rgba) => {
                if stream.area.refine(tile.rect) {
                    opaque(&mut rgba);
                    stream.changes.push(OverlayChange::Refine(tile.rect, rgba));
                    stream.redraw = true;
                }
            }
            Err(error) => tracing::warn!(%error, "could not decode a refine tile"),
        }
    }

    fn invalidate(&mut self, rects: &[Rect]) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        for rect in rects {
            let cleared = stream.area.invalidate(*rect);
            stream.redraw |= !cleared.is_empty();
            stream
                .changes
                .extend(cleared.into_iter().map(OverlayChange::Clear));
        }
    }

    fn resize(&mut self, size: Size, scale_milli: u32) -> Result<(), WindowsError> {
        self.renderer.idle()?;
        self.buffers.clear();
        self.swap_chain.resize(size, scale_milli)?;
        self.buffers = self.swap_chain.buffers()?;
        self.renderer.view_back_buffers(&self.buffers);
        if let Some(stream) = self.stream.as_mut() {
            stream.redraw = true;
        }
        Ok(())
    }

    fn thumbnail(&mut self, max_edge: u32) -> Option<Vec<u8>> {
        let stream = self.stream.as_mut()?;
        let picture = stream.last.as_ref()?;
        let size = layout::thumbnail(stream.video, max_edge);
        if size.w == 0 || size.h == 0 {
            return None;
        }
        let scene = Scene {
            picture,
            color: stream.color,
            changes: mem::take(&mut stream.changes),
        };
        self.renderer
            .thumbnail(&scene, size)
            .inspect_err(|error| tracing::warn!(%error, "could not draw a thumbnail"))
            .ok()
            .flatten()
    }
}

pub(crate) fn locked(meter: &Mutex<Meter>) -> MutexGuard<'_, Meter> {
    meter.lock().unwrap_or_else(PoisonError::into_inner)
}
