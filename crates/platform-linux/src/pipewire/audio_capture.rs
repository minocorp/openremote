use ::pipewire as pw;
use openremote_media::{AudioBackend, AudioSink, CallError};
use pw::{
    context::ContextRc,
    core::CoreRc,
    main_loop::MainLoopRc,
    properties::properties,
    spa::{
        param::{
            ParamType,
            audio::AudioInfoRaw,
            format::{MediaSubtype, MediaType},
            format_utils,
        },
        pod::Pod,
        utils::Direction,
    },
    stream::{Stream, StreamFlags, StreamListener, StreamRc, StreamState},
};

use super::{audio_format, chunk, loop_thread::LoopThread, pod};
use crate::{
    clock::monotonic_us,
    error::LinuxError,
    pcm::{CHANNELS, PcmFramer, SAMPLE_RATE},
};

const NODE_LATENCY: &str = "480/48000";

#[derive(Default)]
pub(crate) struct PipeWireAudio {
    running: Option<LoopThread>,
}

impl PipeWireAudio {
    pub(crate) fn new() -> Self {
        Self::default()
    }
}

impl AudioBackend for PipeWireAudio {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        self.stop();
        let thread = LoopThread::spawn("openremote-pipewire-audio", move |main_loop| {
            connect(main_loop, sink)
        })?;
        self.running = Some(thread);
        Ok(())
    }

    fn stop(&mut self) {
        self.running = None;
    }
}

struct Capturing {
    sink: Box<dyn AudioSink>,
    framer: PcmFramer,
    decoded: Vec<f32>,
    accepting: bool,
}

struct Running {
    _listener: StreamListener<Capturing>,
    _stream: StreamRc,
    _core: CoreRc,
    _context: ContextRc,
}

fn connect(main_loop: &MainLoopRc, sink: Box<dyn AudioSink>) -> Result<Running, LinuxError> {
    let context =
        ContextRc::new(main_loop, None).map_err(|error| LinuxError::failed("pipewire context", error))?;
    let core = context
        .connect_rc(None)
        .map_err(|_| LinuxError::Unavailable("PipeWire"))?;
    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Production",
        *pw::keys::STREAM_CAPTURE_SINK => "true",
        *pw::keys::NODE_NAME => "openremote-desktop-audio",
        *pw::keys::NODE_LATENCY => NODE_LATENCY,
    };
    let stream = StreamRc::new(core.clone(), "openremote-desktop-audio", props)
        .map_err(|error| LinuxError::failed("pipewire stream", error))?;
    let stopper = main_loop.clone();
    let capturing = Capturing {
        sink,
        framer: PcmFramer::default(),
        decoded: Vec::new(),
        accepting: false,
    };
    let listener = stream
        .add_local_listener_with_user_data(capturing)
        .state_changed(move |_, _, _, new| {
            if let StreamState::Error(error) = new {
                tracing::warn!(error, "pipewire desktop audio stream failed");
                stopper.quit();
            }
        })
        .param_changed(format_changed)
        .process(process)
        .register()
        .map_err(|error| LinuxError::failed("pipewire stream listener", error))?;
    let serialized = pod::serialize_all(vec![audio_format::wanted_format()])?;
    let mut offers = pod::pods(&serialized)?;
    stream
        .connect(
            Direction::Input,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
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

fn format_changed(_: &Stream, capturing: &mut Capturing, id: u32, param: Option<&Pod>) {
    if id != ParamType::Format.as_raw() {
        return;
    }
    capturing.framer.clear();
    capturing.accepting = param.is_some_and(|param| {
        let mut info = AudioInfoRaw::new();
        matches!(
            format_utils::parse_format(param),
            Ok((MediaType::Audio, MediaSubtype::Raw))
        ) && info.parse(param).is_ok()
            && audio_format::is_wanted(&info)
    });
    if param.is_some() && !capturing.accepting {
        tracing::warn!("pipewire negotiated an audio format other than 48 kHz stereo f32");
    }
}

fn process(stream: &Stream, capturing: &mut Capturing) {
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    if !capturing.accepting {
        return;
    }
    let Some(data) = buffer.datas_mut().first_mut() else {
        return;
    };
    let (offset, size) = (data.chunk().offset(), data.chunk().size());
    let Some(bytes) = data
        .data()
        .and_then(|bytes| chunk::chunk_bytes(bytes, offset, size))
    else {
        return;
    };
    audio_format::decode_f32le(bytes, &mut capturing.decoded);
    let cycle_us = stream
        .time()
        .ok()
        .and_then(|time| u64::try_from(time.now() / 1000).ok())
        .filter(|&cycle_us| cycle_us > 0)
        .unwrap_or_else(monotonic_us);
    let capture_us = first_sample_us(cycle_us, capturing.decoded.len());
    let Capturing {
        sink,
        framer,
        decoded,
        ..
    } = capturing;
    framer.push(capture_us, decoded, |at_us, samples| sink.pcm(at_us, samples));
}

fn first_sample_us(cycle_us: u64, samples: usize) -> u64 {
    let duration_us = samples as u64 * 1_000_000 / u64::from(SAMPLE_RATE * CHANNELS);
    cycle_us.saturating_sub(duration_us)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_is_stamped_with_the_time_its_first_sample_was_captured() {
        assert_eq!(first_sample_us(100_000, 960), 90_000);
        assert_eq!(first_sample_us(100_000, 0), 100_000);
    }

    #[test]
    fn a_buffer_longer_than_the_clock_value_never_underflows() {
        assert_eq!(first_sample_us(5_000, 960), 0);
    }
}
