use std::{
    cell::Cell,
    os::fd::OwnedFd,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use ::pipewire as pw;
use openremote_media::{CursorShape, Point};
use pw::{
    buffer::Buffer,
    context::ContextRc,
    core::{CoreRc, Listener as CoreListener},
    main_loop::MainLoopRc,
    properties::properties,
    spa::{
        buffer::{
            Data, DataType,
            meta::{MetaBitmap, MetaCursor, MetaHeader, MetaHeaderFlags, MetaVideoDamage},
        },
        param::{
            ParamType,
            format::{MediaSubtype, MediaType},
            format_utils,
            video::VideoInfoRaw,
        },
        pod::Pod,
        utils::Direction,
    },
    stream::{Stream, StreamFlags, StreamListener, StreamRc, StreamState},
};

use super::{
    chunk,
    cursor_track::{self, CursorSample, CursorTracker},
    ffi,
    loop_thread::LoopThread,
    pacing::FramePacer,
    pod,
    video_format::{self, Negotiated},
};
use crate::{
    capture::{Capture, CaptureEvent, CaptureEvents, Captured},
    clock::monotonic_us,
    cursor::{self, Bitmap},
    damage::Damage,
    error::LinuxError,
    frame::{Dmabuf, INVALID_MODIFIER, Memory, Pixels, Plane},
};

const CURSOR_SCALE_MILLI: u32 = 1000;
const CORE_ID: u32 = 0;
const BROKEN_PIPE: i32 = 32;

pub(crate) fn start_video(
    remote: OwnedFd,
    node_id: u32,
    fps: u32,
    events: CaptureEvents,
) -> Result<Box<dyn Capture>, LinuxError> {
    let fps = Arc::new(AtomicU32::new(fps));
    let shared_fps = Arc::clone(&fps);
    let thread = LoopThread::spawn("openremote-pipewire-video", move |main_loop| {
        connect(main_loop, remote, node_id, events, shared_fps)
    })?;
    Ok(Box::new(VideoCapture { fps, _thread: thread }))
}

struct VideoCapture {
    fps: Arc<AtomicU32>,
    _thread: LoopThread,
}

impl Capture for VideoCapture {
    fn set_fps(&mut self, fps: u32) {
        self.fps.store(fps, Ordering::Relaxed);
    }
}

struct VideoState {
    events: CaptureEvents,
    fps: Arc<AtomicU32>,
    pacer: FramePacer,
    cursor: CursorTracker,
    negotiated: Option<Negotiated>,
}

struct Ending {
    events: CaptureEvents,
    main_loop: MainLoopRc,
    finished: Cell<bool>,
}

impl Ending {
    fn finish(&self) {
        if !self.finished.replace(true) {
            (self.events)(CaptureEvent::Stopped);
            self.main_loop.quit();
        }
    }
}

struct Running {
    _stream_listener: StreamListener<VideoState>,
    _stream: StreamRc,
    _core_listener: CoreListener,
    _core: CoreRc,
    _context: ContextRc,
}

fn connect(
    main_loop: &MainLoopRc,
    remote: OwnedFd,
    node_id: u32,
    events: CaptureEvents,
    fps: Arc<AtomicU32>,
) -> Result<Running, LinuxError> {
    let context =
        ContextRc::new(main_loop, None).map_err(|error| LinuxError::failed("pipewire context", error))?;
    let core = context
        .connect_fd_rc(remote, None)
        .map_err(|error| LinuxError::failed("pipewire connection", error))?;
    let ending = Rc::new(Ending {
        events: Arc::clone(&events),
        main_loop: main_loop.clone(),
        finished: Cell::new(false),
    });
    let core_ending = Rc::clone(&ending);
    let core_listener = core
        .add_listener_local()
        .error(move |id, _, res, message| {
            tracing::debug!(id, res, message, "pipewire core error");
            if ends_capture_on_core_error(id, res) {
                core_ending.finish();
            }
        })
        .register();
    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Video",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Screen",
    };
    let stream = StreamRc::new(core.clone(), "openremote-screen", props)
        .map_err(|error| LinuxError::failed("pipewire stream", error))?;
    let state = VideoState {
        events,
        fps,
        pacer: FramePacer::default(),
        cursor: CursorTracker::default(),
        negotiated: None,
    };
    let stream_listener = stream
        .add_local_listener_with_user_data(state)
        .state_changed(move |_, _, _, new| {
            tracing::debug!(?new, "pipewire video stream state");
            if ends_capture_on_stream_state(&new) {
                ending.finish();
            }
        })
        .param_changed(format_changed)
        .process(process)
        .register()
        .map_err(|error| LinuxError::failed("pipewire stream listener", error))?;
    let serialized = pod::serialize_all(video_format::enum_formats())?;
    let mut offers = pod::pods(&serialized)?;
    stream
        .connect(
            Direction::Input,
            Some(node_id),
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut offers,
        )
        .map_err(|error| LinuxError::failed("pipewire stream connection", error))?;
    Ok(Running {
        _stream_listener: stream_listener,
        _stream: stream,
        _core_listener: core_listener,
        _core: core,
        _context: context,
    })
}

fn ends_capture_on_stream_state(state: &StreamState) -> bool {
    matches!(state, StreamState::Error(_) | StreamState::Unconnected)
}

fn ends_capture_on_core_error(id: u32, res: i32) -> bool {
    id == CORE_ID && res == -BROKEN_PIPE
}

fn format_changed(stream: &Stream, state: &mut VideoState, id: u32, param: Option<&Pod>) {
    if id != ParamType::Format.as_raw() {
        return;
    }
    let Some(param) = param else {
        state.negotiated = None;
        return;
    };
    state.negotiated = parse_format(param);
    let Some(negotiated) = state.negotiated else {
        tracing::warn!("pipewire negotiated a video format that cannot be captured");
        return;
    };
    tracing::debug!(?negotiated, "pipewire video format");
    if let Err(error) = answer(stream, &negotiated) {
        tracing::warn!(%error, "pipewire buffer parameters were not accepted");
    }
}

fn parse_format(param: &Pod) -> Option<Negotiated> {
    let (media_type, media_subtype) = format_utils::parse_format(param).ok()?;
    if media_type != MediaType::Video || media_subtype != MediaSubtype::Raw {
        return None;
    }
    let mut info = VideoInfoRaw::new();
    info.parse(param).ok()?;
    video_format::negotiated(info)
}

fn answer(stream: &Stream, negotiated: &Negotiated) -> Result<(), LinuxError> {
    let mut objects = vec![video_format::buffers_param(negotiated)];
    objects.extend(video_format::meta_params());
    let serialized = pod::serialize_all(objects)?;
    let mut params = pod::pods(&serialized)?;
    stream
        .update_params(&mut params)
        .map_err(|error| LinuxError::failed("pipewire buffer parameters", error))
}

fn process(stream: &Stream, state: &mut VideoState) {
    let mut newest = None;
    while let Some(mut buffer) = stream.dequeue_buffer() {
        if let Some(sample) = cursor_sample(&buffer) {
            let change = state.cursor.observe(sample);
            if let Some(shape) = change.shape {
                (state.events)(CaptureEvent::CursorShape(shape));
            }
            if let Some(placement) = change.placement {
                (state.events)(CaptureEvent::CursorMoved {
                    x: placement.x,
                    y: placement.y,
                    visible: placement.visible,
                });
            }
        }
        if carries_frame(&mut buffer) {
            newest = Some(buffer);
        }
    }
    let (Some(mut buffer), Some(negotiated)) = (newest, state.negotiated) else {
        return;
    };
    let now_us = monotonic_us();
    if !state.pacer.admit(now_us, state.fps.load(Ordering::Relaxed)) {
        return;
    }
    if let Some(captured) = captured(&mut buffer, &negotiated, now_us) {
        (state.events)(CaptureEvent::Frame(captured));
    }
}

fn carries_frame(buffer: &mut Buffer<'_>) -> bool {
    let corrupted = buffer
        .find_meta::<MetaHeader>()
        .is_some_and(|header| header.flags().contains(MetaHeaderFlags::CORRUPTED));
    buffer
        .datas_mut()
        .first()
        .is_some_and(|data| chunk::carries_pixels(data.chunk().size(), corrupted))
}

fn captured(buffer: &mut Buffer<'_>, negotiated: &Negotiated, at_us: u64) -> Option<Captured> {
    let damage = buffer
        .find_meta::<MetaVideoDamage>()
        .map_or(Damage::Unknown, |meta| {
            Damage::Regions(
                meta.iter()
                    .map(|region| {
                        let (position, size) = (region.position(), region.size());
                        (position.x, position.y, size.width, size.height)
                    })
                    .collect(),
            )
        });
    let pixels = pixels(buffer.datas_mut(), negotiated)?;
    let dirty = damage.rects(pixels.size());
    Some(Captured {
        pixels: Arc::new(pixels),
        at_us,
        dirty,
    })
}

fn pixels(datas: &mut [Data], negotiated: &Negotiated) -> Option<Pixels> {
    if datas.first()?.type_() == DataType::DmaBuf {
        dmabuf(datas, negotiated).map(Pixels::Dmabuf)
    } else {
        memory(datas.first_mut()?, negotiated).map(Pixels::Memory)
    }
}

fn dmabuf(datas: &[Data], negotiated: &Negotiated) -> Option<Dmabuf> {
    let planes = datas
        .iter()
        .map(|data| {
            let plane = data.chunk();
            (data.type_() == DataType::DmaBuf).then_some(())?;
            Some(Plane {
                fd: ffi::duplicate(data.fd())?,
                offset: plane.offset(),
                stride: chunk::plane_stride(plane.stride(), negotiated.size.w)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Dmabuf {
        size: negotiated.size,
        fourcc: negotiated.fourcc,
        modifier: negotiated.modifier.unwrap_or(INVALID_MODIFIER),
        planes,
    })
}

fn memory(data: &mut Data, negotiated: &Negotiated) -> Option<Memory> {
    let (offset, size, stride) = {
        let plane = data.chunk();
        (
            plane.offset(),
            plane.size(),
            chunk::plane_stride(plane.stride(), negotiated.size.w)?,
        )
    };
    let bytes = data.data()?;
    let span = chunk::memory_span(offset, size, stride, negotiated.size, bytes.len())?;
    Some(Memory {
        size: negotiated.size,
        fourcc: negotiated.fourcc,
        stride,
        data: bytes[span].to_vec(),
    })
}

fn cursor_sample(buffer: &Buffer<'_>) -> Option<CursorSample> {
    let meta = buffer.find_meta::<MetaCursor>()?;
    let position = meta.position();
    let hotspot = Point {
        x: meta.hotspot().x,
        y: meta.hotspot().y,
    };
    Some(CursorSample {
        visible: meta.is_valid(),
        x: position.x,
        y: position.y,
        shape: meta.bitmap().and_then(|bitmap| cursor_shape(bitmap, hotspot)),
    })
}

fn cursor_shape(bitmap: &MetaBitmap, hotspot: Point) -> Option<CursorShape> {
    if !bitmap.is_valid() {
        return None;
    }
    let size = bitmap.size();
    let bitmap = Bitmap {
        width: size.width,
        height: size.height,
        stride: bitmap.stride().unsigned_abs() as usize,
        pixels: bitmap.bitmap_data()?,
        order: cursor_track::byte_order(bitmap.format())?,
    };
    cursor::shape(&bitmap, hotspot, CURSOR_SCALE_MILLI)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_errored_or_disconnected_stream_ends_the_capture() {
        assert!(ends_capture_on_stream_state(&StreamState::Error("gone".into())));
        assert!(ends_capture_on_stream_state(&StreamState::Unconnected));
        assert!(!ends_capture_on_stream_state(&StreamState::Connecting));
        assert!(!ends_capture_on_stream_state(&StreamState::Paused));
        assert!(!ends_capture_on_stream_state(&StreamState::Streaming));
    }

    #[test]
    fn only_a_broken_pipe_on_the_core_ends_the_capture() {
        assert!(ends_capture_on_core_error(0, -32));
        assert!(!ends_capture_on_core_error(0, -22));
        assert!(!ends_capture_on_core_error(57, -32));
    }
}
