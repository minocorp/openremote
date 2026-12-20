use std::{
    ptr::{self, NonNull},
    slice,
    sync::{Mutex, PoisonError},
};

use dispatch2::{DispatchQoS, DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_graphics::{CGMainDisplayID, CGPreflightScreenCaptureAccess};
use objc2_core_media::{CMAudioFormatDescriptionGetStreamBasicDescription, CMBlockBuffer, CMSampleBuffer};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{SCStream, SCStreamConfiguration, SCStreamOutput, SCStreamOutputType};
use openremote_media::{AudioBackend, AudioSink, CallError};

use crate::{
    capture, cf,
    error::AppleError,
    pcm::{self, Chunker, SampleLayout},
};

const ASSURE_16_BYTE_ALIGNMENT: u32 = 1;
const PLACEHOLDER_EDGE: usize = 2;
const PLACEHOLDER_FPS: u32 = 1;

#[derive(Default)]
pub struct ScreenAudioBackend {
    capture: Option<AudioCapture>,
}

struct AudioCapture {
    stream: Retained<SCStream>,
    _output: Retained<SystemAudioOutput>,
    _queue: DispatchRetained<DispatchQueue>,
}

unsafe impl Send for AudioCapture {}

struct OutputState {
    sink: Box<dyn AudioSink>,
    chunker: Mutex<Chunker>,
}

#[repr(C)]
struct StereoBufferList {
    count: u32,
    buffers: [AudioBuffer; pcm::CHANNELS],
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "OpenRemoteSystemAudioOutput"]
    #[ivars = OutputState]
    struct SystemAudioOutput;

    unsafe impl NSObjectProtocol for SystemAudioOutput {}

    unsafe impl SCStreamOutput for SystemAudioOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn stream_did_output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind != SCStreamOutputType::Audio {
                return;
            }
            let Some((start_us, samples)) = read_audio(sample) else {
                return;
            };
            let chunks = self
                .ivars()
                .chunker
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(start_us, &samples);
            for chunk in chunks {
                self.ivars().sink.pcm(chunk.capture_us, &chunk.samples);
            }
        }
    }
);

impl SystemAudioOutput {
    fn new(sink: Box<dyn AudioSink>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(OutputState {
            sink,
            chunker: Mutex::new(Chunker::default()),
        });
        unsafe { msg_send![super(this), init] }
    }
}

impl std::fmt::Debug for ScreenAudioBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScreenAudioBackend")
            .field("capturing", &self.capture.is_some())
            .finish()
    }
}

impl AudioBackend for ScreenAudioBackend {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        self.capture = None;
        self.capture = Some(AudioCapture::start(sink)?);
        Ok(())
    }

    fn stop(&mut self) {
        self.capture = None;
    }
}

impl AudioCapture {
    fn start(sink: Box<dyn AudioSink>) -> Result<Self, AppleError> {
        if !CGPreflightScreenCaptureAccess() {
            return Err(AppleError::ScreenPermission);
        }
        let display = capture::shareable_display(CGMainDisplayID())?;
        let filter = capture::display_filter(&display);
        let configuration = audio_configuration();
        let output = SystemAudioOutput::new(sink);
        let attributes = DispatchQueueAttr::with_qos_class(None, DispatchQoS::UserInteractive, 0);
        let queue = DispatchQueue::new("openremote.audio", Some(&attributes));
        let stream = unsafe {
            SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &configuration, None)
        };
        let protocol = ProtocolObject::from_ref(&*output);
        for kind in [SCStreamOutputType::Audio, SCStreamOutputType::Screen] {
            unsafe { stream.addStreamOutput_type_sampleHandlerQueue_error(protocol, kind, Some(&queue)) }
                .map_err(|_| AppleError::Unavailable("audio stream output"))?;
        }
        capture::wait_for_completion("startCapture", |handler| capture::start_capture(&stream, handler))?;
        Ok(Self {
            stream,
            _output: output,
            _queue: queue,
        })
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        let stopped = capture::wait_for_completion("stopCapture", |handler| {
            capture::stop_capture(&self.stream, handler);
        });
        if let Err(error) = stopped {
            tracing::debug!(%error, "audio capture had already stopped");
        }
    }
}

fn audio_configuration() -> Retained<SCStreamConfiguration> {
    let configuration = unsafe { SCStreamConfiguration::new() };
    unsafe {
        configuration.setWidth(PLACEHOLDER_EDGE);
        configuration.setHeight(PLACEHOLDER_EDGE);
        configuration.setShowsCursor(false);
        configuration.setCapturesAudio(true);
        configuration.setExcludesCurrentProcessAudio(true);
        configuration.setSampleRate(isize::try_from(pcm::SAMPLE_RATE).unwrap_or(isize::MAX));
        configuration.setChannelCount(pcm::CHANNELS.cast_signed());
    }
    capture::set_frame_interval(&configuration, PLACEHOLDER_FPS);
    configuration
}

fn read_audio(sample: &CMSampleBuffer) -> Option<(u64, Vec<f32>)> {
    let start_us = capture::host_time_us(unsafe { sample.presentation_time_stamp() })?;
    let format = unsafe { sample.format_description() }?;
    let description = unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(&format).as_ref() }?;
    let layout = SampleLayout::of(
        description.mFormatID,
        description.mFormatFlags,
        description.mBitsPerChannel,
        description.mSampleRate,
        description.mChannelsPerFrame,
    )?;
    let mut list = StereoBufferList {
        count: 0,
        buffers: [empty_buffer(), empty_buffer()],
    };
    let mut block: *mut CMBlockBuffer = ptr::null_mut();
    let status = unsafe {
        sample.audio_buffer_list_with_retained_block_buffer(
            ptr::null_mut(),
            NonNull::from(&mut list).cast::<AudioBufferList>().as_ptr(),
            size_of::<StereoBufferList>(),
            None,
            None,
            ASSURE_16_BYTE_ALIGNMENT,
            &raw mut block,
        )
    };
    let _block = cf::take_created(block);
    if status != 0 {
        return None;
    }
    let count = (list.count as usize).min(list.buffers.len());
    let channels: Vec<&[f32]> = list.buffers[..count]
        .iter()
        .map(|buffer| unsafe { floats(buffer) })
        .collect();
    Some((start_us, layout.to_stereo(&channels)))
}

const fn empty_buffer() -> AudioBuffer {
    AudioBuffer {
        mNumberChannels: 0,
        mDataByteSize: 0,
        mData: ptr::null_mut(),
    }
}

unsafe fn floats(buffer: &AudioBuffer) -> &[f32] {
    if buffer.mData.is_null() {
        return &[];
    }
    unsafe {
        slice::from_raw_parts(
            buffer.mData.cast::<f32>(),
            buffer.mDataByteSize as usize / size_of::<f32>(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;

    struct Chunks(Mutex<mpsc::Sender<(u64, usize)>>);

    impl AudioSink for Chunks {
        fn pcm(&self, capture_us: u64, samples: &[f32]) {
            let _ = self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .send((capture_us, samples.len()));
        }
    }

    #[test]
    #[ignore = "needs Screen Recording permission and something playing audio"]
    fn system_audio_arrives_in_ten_millisecond_stereo_chunks_on_the_monotonic_clock() {
        let (sender, receiver) = mpsc::channel();
        let mut backend = ScreenAudioBackend::default();
        backend.start(Box::new(Chunks(Mutex::new(sender)))).unwrap();
        let (first_us, length) = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        let (second_us, _) = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        backend.stop();
        assert_eq!(length, 960);
        assert_eq!(second_us - first_us, 10_000);
        let now = crate::system::monotonic_us();
        assert!(first_us <= now && now - first_us < 5_000_000);
    }
}
