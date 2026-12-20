use std::{
    ptr::NonNull,
    slice,
    sync::{Arc, Mutex, PoisonError},
};

use block2::RcBlock;
use objc2::{AllocAnyThread, rc::Retained, runtime::Bool};
use objc2_avf_audio::{AVAudioEngine, AVAudioFormat, AVAudioFrameCount, AVAudioSourceNode};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList, AudioTimeStamp};
use openremote_media::{AudioOutput, AudioOutputFactory, CallError};

use crate::{error::AppleError, sample_queue::SampleQueue};

const SAMPLE_RATE: f64 = 48_000.0;
const CHANNELS: u32 = 2;
const QUEUE_FRAMES: usize = 4_800;
const NO_ERROR: i32 = 0;

#[derive(Debug, Clone, Copy, Default)]
pub struct EngineAudioOutputFactory;

struct EngineAudioOutput {
    engine: Retained<AVAudioEngine>,
    queue: Arc<Mutex<SampleQueue>>,
}

unsafe impl Send for EngineAudioOutput {}

impl AudioOutputFactory for EngineAudioOutputFactory {
    fn open(&self) -> Result<Box<dyn AudioOutput>, CallError> {
        Ok(Box::new(EngineAudioOutput::start()?))
    }
}

impl EngineAudioOutput {
    fn start() -> Result<Self, AppleError> {
        let queue = Arc::new(Mutex::new(SampleQueue::with_capacity_frames(QUEUE_FRAMES)));
        let format = unsafe {
            AVAudioFormat::initStandardFormatWithSampleRate_channels(
                AVAudioFormat::alloc(),
                SAMPLE_RATE,
                CHANNELS,
            )
        }
        .ok_or(AppleError::Unavailable("audio format"))?;
        let render_queue = Arc::clone(&queue);
        let render = RcBlock::new(
            move |silence: NonNull<Bool>,
                  _time: NonNull<AudioTimeStamp>,
                  frames: AVAudioFrameCount,
                  buffers: NonNull<AudioBufferList>| {
                let mut queue = render_queue.lock().unwrap_or_else(PoisonError::into_inner);
                let written = unsafe { render_into(&mut queue, frames, buffers) };
                if written == 0 {
                    unsafe { silence.write(Bool::YES) };
                }
                NO_ERROR
            },
        );
        let engine = unsafe { AVAudioEngine::new() };
        unsafe {
            let source = AVAudioSourceNode::initWithFormat_renderBlock(
                AVAudioSourceNode::alloc(),
                &format,
                RcBlock::as_ptr(&render),
            );
            engine.attachNode(&source);
            engine.connect_to_format(&source, &engine.mainMixerNode(), Some(&format));
            engine.prepare();
            engine
                .startAndReturnError()
                .map_err(|_| AppleError::Unavailable("audio output"))?;
        }
        Ok(Self { engine, queue })
    }
}

impl AudioOutput for EngineAudioOutput {
    fn play(&mut self, samples: &[f32]) {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(samples);
    }
}

impl Drop for EngineAudioOutput {
    fn drop(&mut self) {
        unsafe { self.engine.stop() };
    }
}

unsafe fn render_into(
    queue: &mut SampleQueue,
    frames: AVAudioFrameCount,
    buffers: NonNull<AudioBufferList>,
) -> usize {
    let list = buffers.as_ptr();
    let count = unsafe { (*list).mNumberBuffers } as usize;
    let first = unsafe { (&raw mut (*list).mBuffers).cast::<AudioBuffer>() };
    let buffers = unsafe { slice::from_raw_parts_mut(first, count) };
    let mut channels = buffers
        .iter_mut()
        .map(|buffer| unsafe { samples_of(buffer, frames) });
    match (channels.next(), channels.next()) {
        (Some(left), Some(right)) => queue.fill(left, right),
        (Some(mono), None) => {
            mono.fill(0.0);
            0
        }
        _ => 0,
    }
}

unsafe fn samples_of(buffer: &mut AudioBuffer, frames: AVAudioFrameCount) -> &mut [f32] {
    let available = buffer.mDataByteSize as usize / size_of::<f32>();
    let length = available.min(frames as usize);
    if buffer.mData.is_null() || length == 0 {
        return &mut [];
    }
    unsafe { slice::from_raw_parts_mut(buffer.mData.cast::<f32>(), length) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(C)]
    struct StereoList {
        count: u32,
        buffers: [AudioBuffer; 2],
    }

    fn stereo_list(left: &mut [f32], right: &mut [f32]) -> StereoList {
        let buffer = |samples: &mut [f32]| AudioBuffer {
            mNumberChannels: 1,
            mDataByteSize: u32::try_from(size_of_val(samples)).unwrap(),
            mData: samples.as_mut_ptr().cast(),
        };
        StereoList {
            count: 2,
            buffers: [buffer(left), buffer(right)],
        }
    }

    #[test]
    fn rendering_splits_queued_frames_into_both_channel_buffers() {
        let mut queue = SampleQueue::with_capacity_frames(16);
        queue.push(&[0.1, 0.2, 0.3, 0.4]);
        let (mut left, mut right) = ([9.0; 3], [9.0; 3]);
        let mut list = stereo_list(&mut left, &mut right);
        let pointer = NonNull::from(&mut list).cast::<AudioBufferList>();
        let written = unsafe { render_into(&mut queue, 3, pointer) };
        assert_eq!(written, 2);
        assert_eq!((left, right), ([0.1, 0.3, 0.0], [0.2, 0.4, 0.0]));
    }

    #[test]
    fn rendering_never_writes_past_the_requested_frames() {
        let mut queue = SampleQueue::with_capacity_frames(16);
        queue.push(&[1.0; 8]);
        let (mut left, mut right) = ([9.0; 4], [9.0; 4]);
        let mut list = stereo_list(&mut left, &mut right);
        let pointer = NonNull::from(&mut list).cast::<AudioBufferList>();
        assert_eq!(unsafe { render_into(&mut queue, 2, pointer) }, 2);
        assert_eq!(left, [1.0, 1.0, 9.0, 9.0]);
    }

    #[test]
    #[ignore = "plays through the default output device"]
    fn an_output_opens_on_the_default_device_and_accepts_samples() {
        let mut output = EngineAudioOutputFactory.open().unwrap();
        output.play(&[0.0; 960]);
    }
}
