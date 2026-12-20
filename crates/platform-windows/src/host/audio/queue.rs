use std::collections::VecDeque;

use super::pcm::CHANNELS;

const MAX_QUEUED_FRAMES: usize = 4_800;

#[derive(Debug, Default)]
pub(crate) struct PlaybackQueue {
    samples: VecDeque<f32>,
}

impl PlaybackQueue {
    pub(crate) fn push(&mut self, samples: &[f32]) {
        self.samples.extend(samples);
        let channels = usize::from(CHANNELS);
        let limit = MAX_QUEUED_FRAMES * channels;
        if self.samples.len() > limit {
            let excess = (self.samples.len() - limit).next_multiple_of(channels);
            self.samples.drain(..excess.min(self.samples.len()));
        }
    }

    pub(crate) fn queued_frames(&self) -> usize {
        self.samples.len() / usize::from(CHANNELS)
    }

    pub(crate) fn fill(&mut self, out: &mut [u8]) {
        for bytes in out.as_chunks_mut::<4>().0 {
            *bytes = self.samples.pop_front().unwrap_or(0.0).to_le_bytes();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(queue: &mut PlaybackQueue, samples: usize) -> Vec<f32> {
        let mut bytes = vec![0xaa; samples * 4];
        queue.fill(&mut bytes);
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&sample| f32::from_le_bytes(sample))
            .collect()
    }

    #[test]
    fn samples_play_in_the_order_they_were_queued() {
        let mut queue = PlaybackQueue::default();
        queue.push(&[0.1, 0.2]);
        queue.push(&[0.3, 0.4]);
        assert_eq!(queue.queued_frames(), 2);
        assert_eq!(drain(&mut queue, 3), [0.1, 0.2, 0.3]);
        assert_eq!(drain(&mut queue, 1), [0.4]);
        assert_eq!(queue.queued_frames(), 0);
    }

    #[test]
    fn an_empty_queue_fills_with_silence() {
        let mut queue = PlaybackQueue::default();
        queue.push(&[0.5, -0.5]);
        assert_eq!(drain(&mut queue, 4), [0.5, -0.5, 0.0, 0.0]);
    }

    #[test]
    fn an_overfull_queue_drops_its_oldest_whole_frames() {
        let mut queue = PlaybackQueue::default();
        let samples: Vec<f32> = (0..(MAX_QUEUED_FRAMES + 3) * 2)
            .map(|sample| f32::from(u16::try_from(sample).unwrap()))
            .collect();
        queue.push(&samples);
        assert_eq!(queue.queued_frames(), MAX_QUEUED_FRAMES);
        assert_eq!(drain(&mut queue, 2), [6.0, 7.0]);
    }
}
