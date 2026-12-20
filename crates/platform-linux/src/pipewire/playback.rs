use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ::pipewire as pw;
use openremote_media::{AudioOutput, AudioOutputFactory, CallError};
use pw::{
    context::ContextRc,
    core::CoreRc,
    main_loop::MainLoopRc,
    properties::properties,
    spa::utils::Direction,
    stream::{Stream, StreamFlags, StreamListener, StreamRc, StreamState},
};

use super::{
    audio_format::{self, FRAME_BYTES},
    jitter_ring::JitterRing,
    loop_thread::LoopThread,
    pod,
};
use crate::error::LinuxError;

const NODE_LATENCY: &str = "480/48000";

#[derive(Debug, Default, Clone, Copy)]
pub struct PipeWireAudioOutputFactory(());

impl PipeWireAudioOutputFactory {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AudioOutputFactory for PipeWireAudioOutputFactory {
    fn open(&self) -> Result<Box<dyn AudioOutput>, CallError> {
        let ring = Arc::new(Mutex::new(JitterRing::default()));
        let shared = Arc::clone(&ring);
        let thread = LoopThread::spawn("openremote-pipewire-playback", move |main_loop| {
            connect(main_loop, shared)
        })?;
        Ok(Box::new(PipeWireAudioOutput {
            ring,
            _thread: thread,
        }))
    }
}

struct PipeWireAudioOutput {
    ring: Arc<Mutex<JitterRing>>,
    _thread: LoopThread,
}

impl AudioOutput for PipeWireAudioOutput {
    fn play(&mut self, samples: &[f32]) {
        lock(&self.ring).push(samples);
    }
}

struct Running {
    _listener: StreamListener<Arc<Mutex<JitterRing>>>,
    _stream: StreamRc,
    _core: CoreRc,
    _context: ContextRc,
}

fn lock(ring: &Mutex<JitterRing>) -> MutexGuard<'_, JitterRing> {
    ring.lock().unwrap_or_else(PoisonError::into_inner)
}

fn connect(main_loop: &MainLoopRc, ring: Arc<Mutex<JitterRing>>) -> Result<Running, LinuxError> {
    let context =
        ContextRc::new(main_loop, None).map_err(|error| LinuxError::failed("pipewire context", error))?;
    let core = context
        .connect_rc(None)
        .map_err(|_| LinuxError::Unavailable("PipeWire"))?;
    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Playback",
        *pw::keys::MEDIA_ROLE => "Game",
        *pw::keys::NODE_NAME => "openremote-remote-audio",
        *pw::keys::NODE_LATENCY => NODE_LATENCY,
    };
    let stream = StreamRc::new(core.clone(), "openremote-remote-audio", props)
        .map_err(|error| LinuxError::failed("pipewire stream", error))?;
    let stopper = main_loop.clone();
    let listener = stream
        .add_local_listener_with_user_data(ring)
        .state_changed(move |_, _, _, new| {
            if let StreamState::Error(error) = new {
                tracing::warn!(error, "pipewire playback stream failed");
                stopper.quit();
            }
        })
        .process(process)
        .register()
        .map_err(|error| LinuxError::failed("pipewire stream listener", error))?;
    let serialized = pod::serialize_all(vec![audio_format::wanted_format()])?;
    let mut offers = pod::pods(&serialized)?;
    stream
        .connect(
            Direction::Output,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
            &mut offers,
        )
        .map_err(|error| LinuxError::failed("pipewire stream connection", error))?;
    Ok(Running {
        _listener: listener,
        _stream: stream,
        _core: core,
        _context: context,
    })
}

fn process(stream: &Stream, ring: &mut Arc<Mutex<JitterRing>>) {
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    let requested = buffer.requested();
    let Some(data) = buffer.datas_mut().first_mut() else {
        return;
    };
    let frames = frames_to_fill(requested, data.as_raw().maxsize);
    let Some(bytes) = data
        .data()
        .and_then(|bytes| bytes.get_mut(..frames * FRAME_BYTES))
    else {
        return;
    };
    lock(ring).fill(bytes);
    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = i32::try_from(FRAME_BYTES).unwrap_or_default();
    *chunk.size_mut() = u32::try_from(frames * FRAME_BYTES).unwrap_or_default();
}

fn frames_to_fill(requested: u64, buffer_bytes: u32) -> usize {
    let capacity = buffer_bytes as usize / FRAME_BYTES;
    match usize::try_from(requested) {
        Ok(0) | Err(_) => capacity,
        Ok(requested) => requested.min(capacity),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stream_is_filled_with_the_frames_it_asked_for() {
        assert_eq!(frames_to_fill(480, 8192 * 8), 480);
    }

    #[test]
    fn a_small_buffer_limits_the_frames() {
        assert_eq!(frames_to_fill(480, 400 * 8 + 3), 400);
    }

    #[test]
    fn without_a_request_the_whole_buffer_is_filled() {
        assert_eq!(frames_to_fill(0, 1024 * 8), 1024);
    }
}
