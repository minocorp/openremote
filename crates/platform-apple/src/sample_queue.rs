use std::collections::VecDeque;

pub(crate) const CHANNELS: usize = 2;

#[derive(Debug)]
pub(crate) struct SampleQueue {
    samples: VecDeque<f32>,
    capacity: usize,
}

impl SampleQueue {
    pub(crate) fn with_capacity_frames(frames: usize) -> Self {
        let capacity = frames * CHANNELS;
        Self {
            samples: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    pub(crate) fn push(&mut self, interleaved: &[f32]) {
        let whole = interleaved.len() - interleaved.len() % CHANNELS;
        self.samples.extend(&interleaved[..whole]);
        let excess = self.samples.len().saturating_sub(self.capacity);
        self.samples.drain(..excess);
    }

    pub(crate) fn fill(&mut self, left: &mut [f32], right: &mut [f32]) -> usize {
        let frames = left.len().min(right.len()).min(self.samples.len() / CHANNELS);
        for (left, right) in left.iter_mut().zip(right.iter_mut()).take(frames) {
            *left = self.samples.pop_front().unwrap_or(0.0);
            *right = self.samples.pop_front().unwrap_or(0.0);
        }
        left[frames..].fill(0.0);
        right[frames..].fill(0.0);
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_frames_play_in_order_split_into_channels() {
        let mut queue = SampleQueue::with_capacity_frames(8);
        queue.push(&[1.0, -1.0, 2.0, -2.0]);
        queue.push(&[3.0, -3.0]);
        let (mut left, mut right) = ([9.0; 2], [9.0; 2]);
        assert_eq!(queue.fill(&mut left, &mut right), 2);
        assert_eq!((left, right), ([1.0, 2.0], [-1.0, -2.0]));
        assert_eq!(queue.fill(&mut left, &mut right), 1);
        assert_eq!((left, right), ([3.0, 0.0], [-3.0, 0.0]));
    }

    #[test]
    fn an_empty_queue_plays_silence() {
        let mut queue = SampleQueue::with_capacity_frames(8);
        let (mut left, mut right) = ([5.0; 3], [5.0; 3]);
        assert_eq!(queue.fill(&mut left, &mut right), 0);
        assert_eq!((left, right), ([0.0; 3], [0.0; 3]));
    }

    #[test]
    fn a_full_queue_drops_the_oldest_frames() {
        let mut queue = SampleQueue::with_capacity_frames(2);
        queue.push(&[1.0, 1.0, 2.0, 2.0, 3.0, 3.0]);
        let (mut left, mut right) = ([0.0; 2], [0.0; 2]);
        queue.fill(&mut left, &mut right);
        assert_eq!(left, [2.0, 3.0]);
    }

    #[test]
    fn a_dangling_half_frame_is_ignored() {
        let mut queue = SampleQueue::with_capacity_frames(4);
        queue.push(&[1.0, 1.0, 7.0]);
        queue.push(&[2.0, 2.0]);
        let (mut left, mut right) = ([0.0; 2], [0.0; 2]);
        assert_eq!(queue.fill(&mut left, &mut right), 2);
        assert_eq!(right, [1.0, 2.0]);
    }
}
