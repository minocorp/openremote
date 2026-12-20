use std::fmt;
use std::sync::Arc;

use openremote_media::{AudioBackend, AudioSink, CallError};
use parking_lot::Mutex;

const CHUNK_US: u64 = 10_000;
const CHUNK_SAMPLES: usize = 960;
const SILENCE: [f32; CHUNK_SAMPLES] = [0.0; CHUNK_SAMPLES];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCall {
    Start,
    Stop,
}

#[derive(Clone, Default)]
pub struct FakeAudio {
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    calls: Vec<AudioCall>,
    capture: Option<Capture>,
}

struct Capture {
    sink: Arc<dyn AudioSink>,
    next_chunk_us: Option<u64>,
}

impl FakeAudio {
    pub fn calls(&self) -> Vec<AudioCall> {
        self.shared.lock().calls.clone()
    }

    pub fn tick(&self, now_us: u64) {
        let Some((sink, chunks)) = self
            .shared
            .lock()
            .capture
            .as_mut()
            .map(|capture| capture.due(now_us))
        else {
            return;
        };
        for capture_us in chunks {
            sink.pcm(capture_us, &SILENCE);
        }
    }
}

impl fmt::Debug for FakeAudio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeAudio")
            .field("calls", &self.calls())
            .finish_non_exhaustive()
    }
}

impl Capture {
    fn due(&mut self, now_us: u64) -> (Arc<dyn AudioSink>, Vec<u64>) {
        let mut chunks = Vec::new();
        let mut capture_us = self.next_chunk_us.unwrap_or(now_us);
        while capture_us <= now_us {
            chunks.push(capture_us);
            capture_us += CHUNK_US;
        }
        self.next_chunk_us = Some(capture_us);
        (Arc::clone(&self.sink), chunks)
    }
}

impl AudioBackend for FakeAudio {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(AudioCall::Start);
        shared.capture = Some(Capture {
            sink: Arc::from(sink),
            next_chunk_us: None,
        });
        Ok(())
    }

    fn stop(&mut self) {
        let mut shared = self.shared.lock();
        shared.calls.push(AudioCall::Stop);
        shared.capture = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::witness::{Seen, Witness};

    #[test]
    fn ticking_emits_ten_millisecond_chunks_of_stereo_48_khz_samples() {
        let mut audio = FakeAudio::default();
        let witness = Witness::default();
        audio.start(witness.boxed()).unwrap();
        audio.tick(5_000);
        audio.tick(30_000);
        let chunks = [5_000, 15_000, 25_000].map(|capture_us| Seen::Pcm {
            capture_us,
            samples: 960,
        });
        assert_eq!(witness.take(), chunks);
    }

    #[test]
    fn a_stopped_capture_emits_nothing() {
        let mut audio = FakeAudio::default();
        let witness = Witness::default();
        audio.start(witness.boxed()).unwrap();
        audio.stop();
        audio.tick(50_000);
        assert_eq!(witness.take(), Vec::<Seen>::new());
        assert_eq!(audio.calls(), vec![AudioCall::Start, AudioCall::Stop]);
    }
}
