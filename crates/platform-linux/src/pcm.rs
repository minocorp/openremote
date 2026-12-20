pub(crate) const SAMPLE_RATE: u32 = 48_000;
pub(crate) const CHANNELS: u32 = 2;
pub(crate) const FRAME_SAMPLES: usize = (SAMPLE_RATE / 100 * CHANNELS) as usize;
const FRAME_US: u64 = 10_000;

#[derive(Debug, Default)]
pub(crate) struct PcmFramer {
    pending: Vec<f32>,
}

impl PcmFramer {
    pub(crate) fn push(&mut self, capture_us: u64, samples: &[f32], mut emit: impl FnMut(u64, &[f32])) {
        let mut start_us = capture_us.saturating_sub(duration_us(self.pending.len()));
        self.pending.extend_from_slice(samples);
        let whole = self.pending.len() / FRAME_SAMPLES * FRAME_SAMPLES;
        for frame in self.pending[..whole].as_chunks::<FRAME_SAMPLES>().0 {
            emit(start_us, frame);
            start_us += FRAME_US;
        }
        self.pending.drain(..whole);
    }

    pub(crate) fn clear(&mut self) {
        self.pending.clear();
    }
}

fn duration_us(samples: usize) -> u64 {
    samples as u64 * 1_000_000 / u64::from(SAMPLE_RATE * CHANNELS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(framer: &mut PcmFramer, capture_us: u64, samples: &[f32]) -> Vec<(u64, usize, f32)> {
        let mut out = Vec::new();
        framer.push(capture_us, samples, |at, frame| {
            out.push((at, frame.len(), frame[0]));
        });
        out
    }

    #[test]
    fn ten_millisecond_frames_hold_960_interleaved_samples() {
        assert_eq!(FRAME_SAMPLES, 960);
    }

    #[test]
    fn samples_are_cut_into_whole_frames_and_the_rest_waits() {
        let mut framer = PcmFramer::default();
        let samples: Vec<f32> = (0..2500u16).map(f32::from).collect();
        assert_eq!(
            frames(&mut framer, 1_000, &samples),
            vec![(1_000, 960, 0.0), (11_000, 960, 960.0)]
        );
        let more: Vec<f32> = (2500..2880u16).map(f32::from).collect();
        assert_eq!(
            frames(&mut framer, 27_000, &more),
            vec![(27_000 - 6_041, 960, 1920.0)]
        );
    }

    #[test]
    fn short_pushes_accumulate_until_a_frame_is_full() {
        let mut framer = PcmFramer::default();
        assert_eq!(frames(&mut framer, 0, &[0.5; 480]), vec![]);
        assert_eq!(frames(&mut framer, 5_000, &[0.25; 480]), vec![(0, 960, 0.5)]);
    }

    #[test]
    fn clearing_drops_the_partial_frame() {
        let mut framer = PcmFramer::default();
        frames(&mut framer, 0, &[1.0; 500]);
        framer.clear();
        assert_eq!(frames(&mut framer, 50_000, &[2.0; 960]), vec![(50_000, 960, 2.0)]);
    }
}
