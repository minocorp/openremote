use std::collections::VecDeque;

use crate::pcm::CHANNELS;

pub(super) const MAX_QUEUED_FRAMES: usize = 4_800;

#[derive(Debug, Default)]
pub(super) struct JitterRing {
    samples: VecDeque<f32>,
}

impl JitterRing {
    pub(super) fn push(&mut self, samples: &[f32]) {
        self.samples.extend(samples);
        let channels = CHANNELS as usize;
        let limit = MAX_QUEUED_FRAMES * channels;
        if self.samples.len() > limit {
            let excess = (self.samples.len() - limit).next_multiple_of(channels);
            self.samples.drain(..excess.min(self.samples.len()));
        }
    }

    pub(super) fn fill(&mut self, out: &mut [u8]) {
        for bytes in out.as_chunks_mut::<4>().0 {
            *bytes = self.samples.pop_front().unwrap_or(0.0).to_le_bytes();
        }
    }

    #[cfg(test)]
    fn queued_frames(&self) -> usize {
        self.samples.len() / CHANNELS as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(ring: &mut JitterRing, samples: usize) -> Vec<f32> {
        let mut bytes = vec![0xaa; samples * 4];
        ring.fill(&mut bytes);
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&sample| f32::from_le_bytes(sample))
            .collect()
    }

    #[test]
    fn samples_play_in_the_order_they_arrived() {
        let mut ring = JitterRing::default();
        ring.push(&[0.1, 0.2]);
        ring.push(&[0.3, 0.4]);
        assert_eq!(ring.queued_frames(), 2);
        assert_eq!(drain(&mut ring, 3), [0.1, 0.2, 0.3]);
        assert_eq!(drain(&mut ring, 1), [0.4]);
        assert_eq!(ring.queued_frames(), 0);
    }

    #[test]
    fn an_empty_ring_plays_silence() {
        let mut ring = JitterRing::default();
        ring.push(&[0.5, -0.5]);
        assert_eq!(drain(&mut ring, 4), [0.5, -0.5, 0.0, 0.0]);
        assert_eq!(drain(&mut ring, 2), [0.0, 0.0]);
    }

    #[test]
    fn an_overfull_ring_drops_its_oldest_whole_frames() {
        let mut ring = JitterRing::default();
        let samples: Vec<f32> = (0..(MAX_QUEUED_FRAMES + 3) * 2)
            .map(|sample| f32::from(u16::try_from(sample).unwrap()))
            .collect();
        ring.push(&samples);
        assert_eq!(ring.queued_frames(), MAX_QUEUED_FRAMES);
        assert_eq!(drain(&mut ring, 2), [6.0, 7.0]);
    }

    #[test]
    fn one_push_larger_than_the_ring_keeps_only_the_newest_samples() {
        let mut ring = JitterRing::default();
        let samples = vec![1.0; MAX_QUEUED_FRAMES * 6];
        ring.push(&samples);
        assert_eq!(ring.queued_frames(), MAX_QUEUED_FRAMES);
    }
}
