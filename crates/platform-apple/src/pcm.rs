pub(crate) const SAMPLE_RATE: u32 = 48_000;
pub(crate) const CHANNELS: usize = 2;
pub(crate) const CHUNK_FRAMES: usize = 480;
const CHUNK_SAMPLES: usize = CHUNK_FRAMES * CHANNELS;
const MICROS_PER_SECOND: u64 = 1_000_000;
const MAX_GAP_US: u64 = 10_000;
const LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
const FLAG_FLOAT: u32 = 1;
const FLAG_NON_INTERLEAVED: u32 = 1 << 5;
const FLOAT_BITS: u32 = 32;
const RATE_TOLERANCE_HZ: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SampleLayout {
    interleaved: bool,
    channels: usize,
}

impl SampleLayout {
    pub(crate) fn of(format_id: u32, flags: u32, bits: u32, sample_rate: f64, channels: u32) -> Option<Self> {
        let usable = format_id == LINEAR_PCM
            && flags & FLAG_FLOAT != 0
            && bits == FLOAT_BITS
            && (sample_rate - f64::from(SAMPLE_RATE)).abs() < RATE_TOLERANCE_HZ
            && channels > 0;
        usable.then_some(Self {
            interleaved: flags & FLAG_NON_INTERLEAVED == 0,
            channels: channels as usize,
        })
    }

    pub(crate) fn to_stereo(self, buffers: &[&[f32]]) -> Vec<f32> {
        match (self.interleaved, buffers) {
            (false, buffers) => interleave(buffers),
            (true, [samples, ..]) if self.channels == CHANNELS => samples.to_vec(),
            (true, [samples, ..]) => samples
                .chunks_exact(self.channels)
                .flat_map(|frame| [frame[0], frame.get(1).copied().unwrap_or(frame[0])])
                .collect(),
            (true, []) => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chunk {
    pub(crate) capture_us: u64,
    pub(crate) samples: Vec<f32>,
}

#[derive(Debug, Default)]
pub(crate) struct Chunker {
    pending: Vec<f32>,
    pending_start_us: u64,
}

impl Chunker {
    pub(crate) fn push(&mut self, start_us: u64, interleaved: &[f32]) -> Vec<Chunk> {
        let expected_us = self.pending_start_us + frames_to_us(self.pending.len() / CHANNELS);
        if self.pending.is_empty() || start_us.abs_diff(expected_us) > MAX_GAP_US {
            self.pending.clear();
            self.pending_start_us = start_us;
        }
        self.pending.extend_from_slice(interleaved);
        let whole = self.pending.len() / CHUNK_SAMPLES * CHUNK_SAMPLES;
        let chunks: Vec<Chunk> = self.pending[..whole]
            .as_chunks::<CHUNK_SAMPLES>()
            .0
            .iter()
            .enumerate()
            .map(|(index, samples)| Chunk {
                capture_us: self.pending_start_us + frames_to_us(index * CHUNK_FRAMES),
                samples: samples.to_vec(),
            })
            .collect();
        self.pending.drain(..whole);
        self.pending_start_us += frames_to_us(chunks.len() * CHUNK_FRAMES);
        chunks
    }
}

pub(crate) fn interleave(channels: &[&[f32]]) -> Vec<f32> {
    match channels {
        [mono] => mono.iter().flat_map(|&sample| [sample, sample]).collect(),
        [left, right, ..] => left
            .iter()
            .zip(right.iter())
            .flat_map(|(&l, &r)| [l, r])
            .collect(),
        [] => Vec::new(),
    }
}

fn frames_to_us(frames: usize) -> u64 {
    u64::try_from(frames).unwrap_or(u64::MAX) * MICROS_PER_SECOND / u64::from(SAMPLE_RATE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOAT_PLANAR: u32 = FLAG_FLOAT | FLAG_NON_INTERLEAVED;

    #[test]
    fn only_48_khz_float_pcm_is_accepted() {
        assert!(SampleLayout::of(LINEAR_PCM, FLOAT_PLANAR, 32, 48_000.0, 2).is_some());
        assert_eq!(SampleLayout::of(LINEAR_PCM, FLOAT_PLANAR, 32, 44_100.0, 2), None);
        assert_eq!(SampleLayout::of(LINEAR_PCM, 0, 16, 48_000.0, 2), None);
        assert_eq!(
            SampleLayout::of(u32::from_be_bytes(*b"aac "), FLOAT_PLANAR, 32, 48_000.0, 2),
            None
        );
        assert_eq!(SampleLayout::of(LINEAR_PCM, FLOAT_PLANAR, 32, 48_000.0, 0), None);
    }

    #[test]
    fn every_layout_becomes_interleaved_stereo() {
        let planar = SampleLayout::of(LINEAR_PCM, FLOAT_PLANAR, 32, 48_000.0, 2).unwrap();
        assert_eq!(
            planar.to_stereo(&[&[1.0, 2.0], &[3.0, 4.0]]),
            [1.0, 3.0, 2.0, 4.0]
        );
        let stereo = SampleLayout::of(LINEAR_PCM, FLAG_FLOAT, 32, 48_000.0, 2).unwrap();
        assert_eq!(stereo.to_stereo(&[&[1.0, 3.0, 2.0, 4.0]]), [1.0, 3.0, 2.0, 4.0]);
        let mono = SampleLayout::of(LINEAR_PCM, FLAG_FLOAT, 32, 48_000.0, 1).unwrap();
        assert_eq!(mono.to_stereo(&[&[1.0, 2.0]]), [1.0, 1.0, 2.0, 2.0]);
        let surround = SampleLayout::of(LINEAR_PCM, FLAG_FLOAT, 32, 48_000.0, 3).unwrap();
        assert_eq!(
            surround.to_stereo(&[&[1.0, 2.0, 9.0, 3.0, 4.0, 9.0]]),
            [1.0, 2.0, 3.0, 4.0]
        );
    }

    fn frames(count: usize, value: f32) -> Vec<f32> {
        vec![value; count * CHANNELS]
    }

    #[test]
    fn a_buffer_of_exactly_ten_milliseconds_is_one_chunk() {
        let mut chunker = Chunker::default();
        let chunks = chunker.push(1_000, &frames(480, 0.5));
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].capture_us, 1_000);
        assert_eq!(chunks[0].samples.len(), 960);
    }

    #[test]
    fn leftovers_carry_into_the_next_buffer_with_continuous_timestamps() {
        let mut chunker = Chunker::default();
        let first = chunker.push(0, &frames(1024, 0.1));
        assert_eq!(
            first.iter().map(|chunk| chunk.capture_us).collect::<Vec<_>>(),
            [0, 10_000]
        );
        let second = chunker.push(21_333, &frames(1024, 0.2));
        assert_eq!(
            second.iter().map(|chunk| chunk.capture_us).collect::<Vec<_>>(),
            [20_000, 30_000]
        );
        assert_eq!(&second[0].samples[..128], &frames(64, 0.1)[..]);
        assert_eq!(second[0].samples[128], 0.2);
    }

    #[test]
    fn a_gap_in_capture_time_drops_the_leftovers_and_restarts_the_clock() {
        let mut chunker = Chunker::default();
        chunker.push(0, &frames(100, 0.1));
        let chunks = chunker.push(500_000, &frames(480, 0.2));
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].capture_us, 500_000);
        assert!(
            chunks[0]
                .samples
                .iter()
                .all(|&sample| (sample - 0.2).abs() < f32::EPSILON)
        );
    }

    #[test]
    fn mono_is_duplicated_and_stereo_is_interleaved() {
        assert_eq!(interleave(&[&[1.0, 2.0]]), [1.0, 1.0, 2.0, 2.0]);
        assert_eq!(interleave(&[&[1.0, 2.0], &[-1.0, -2.0]]), [1.0, -1.0, 2.0, -2.0]);
        assert_eq!(interleave(&[]), Vec::<f32>::new());
    }
}
