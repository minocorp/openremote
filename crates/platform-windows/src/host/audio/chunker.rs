use super::pcm::CHANNELS;

pub(crate) const CHUNK_FRAMES: usize = 480;
const CHUNK_US: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Packet<'a> {
    Audio(&'a [f32]),
    Silence(usize),
}

#[derive(Debug, Default)]
pub(crate) struct Chunker {
    pending: Vec<f32>,
    start_us: Option<u64>,
}

impl Chunker {
    pub(crate) fn push(&mut self, at_us: Option<u64>, packet: Packet<'_>, mut emit: impl FnMut(u64, &[f32])) {
        if self.pending.is_empty()
            && let Some(at_us) = at_us
        {
            self.start_us = Some(at_us);
        }
        let Some(mut start_us) = self.start_us else {
            return;
        };
        match packet {
            Packet::Audio(samples) => self.pending.extend_from_slice(samples),
            Packet::Silence(frames) => self
                .pending
                .resize(self.pending.len() + frames * usize::from(CHANNELS), 0.0),
        }
        let mut chunks = self.pending.chunks_exact(CHUNK_FRAMES * usize::from(CHANNELS));
        for chunk in &mut chunks {
            emit(start_us, chunk);
            start_us += CHUNK_US;
        }
        let used = self.pending.len() - chunks.remainder().len();
        self.pending.drain(..used);
        self.start_us = Some(start_us);
    }

    pub(crate) fn reset(&mut self) {
        self.pending.clear();
        self.start_us = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHUNK_SAMPLES: usize = CHUNK_FRAMES * 2;

    fn ramp(from: usize, frames: usize) -> Vec<f32> {
        (from * 2..(from + frames) * 2)
            .map(|sample| f32::from(u16::try_from(sample).unwrap()))
            .collect()
    }

    fn run(chunker: &mut Chunker, packets: &[(Option<u64>, Packet<'_>)]) -> Vec<(u64, Vec<f32>)> {
        let mut chunks = Vec::new();
        for &(at_us, packet) in packets {
            chunker.push(at_us, packet, |capture_us, samples| {
                chunks.push((capture_us, samples.to_vec()));
            });
        }
        chunks
    }

    #[test]
    fn packets_of_any_size_become_exact_ten_millisecond_chunks() {
        let samples = ramp(0, 1_000);
        let cases: [&[usize]; 4] = [&[480, 480], &[1_000], &[300, 300, 400], &[1, 479, 7, 513]];
        for sizes in cases {
            let mut chunker = Chunker::default();
            let mut packets = Vec::new();
            let mut frame = 0;
            for &size in sizes {
                let at_us = 5_000 + u64::try_from(frame).unwrap() * 1_000_000 / 48_000;
                packets.push((
                    Some(at_us),
                    Packet::Audio(&samples[frame * 2..(frame + size) * 2]),
                ));
                frame += size;
            }
            let chunks = run(&mut chunker, &packets);
            let expected: Vec<(u64, Vec<f32>)> = (0..frame / CHUNK_FRAMES)
                .map(|index| {
                    (
                        5_000 + 10_000 * u64::try_from(index).unwrap(),
                        ramp(index * CHUNK_FRAMES, CHUNK_FRAMES),
                    )
                })
                .collect();
            assert_eq!(chunks, expected, "{sizes:?}");
        }
    }

    #[test]
    fn silent_packets_count_as_zeros() {
        let mut chunker = Chunker::default();
        let loud = vec![1.0; 200 * 2];
        let chunks = run(
            &mut chunker,
            &[
                (Some(0), Packet::Audio(&loud)),
                (Some(4_167), Packet::Silence(500)),
            ],
        );
        let mut expected = loud.clone();
        expected.resize(CHUNK_SAMPLES, 0.0);
        assert_eq!(chunks, [(0, expected)]);
        let rest = run(&mut chunker, &[(Some(14_583), Packet::Silence(260))]);
        assert_eq!(rest, [(10_000, vec![0.0; CHUNK_SAMPLES])]);
    }

    #[test]
    fn a_chunk_boundary_re_anchors_on_the_device_clock() {
        let mut chunker = Chunker::default();
        let packet = ramp(0, CHUNK_FRAMES);
        let chunks = run(
            &mut chunker,
            &[
                (Some(1_000), Packet::Audio(&packet)),
                (Some(11_250), Packet::Audio(&packet)),
                (None, Packet::Audio(&packet)),
            ],
        );
        let stamps: Vec<u64> = chunks.iter().map(|&(capture_us, _)| capture_us).collect();
        assert_eq!(stamps, [1_000, 11_250, 21_250]);
    }

    #[test]
    fn packets_without_a_time_before_the_first_timed_one_are_dropped() {
        let mut chunker = Chunker::default();
        let packet = ramp(0, CHUNK_FRAMES);
        let chunks = run(
            &mut chunker,
            &[
                (None, Packet::Audio(&packet)),
                (Some(7), Packet::Silence(CHUNK_FRAMES)),
            ],
        );
        assert_eq!(chunks, [(7, vec![0.0; CHUNK_SAMPLES])]);
    }

    #[test]
    fn a_reset_forgets_the_partial_chunk_and_the_clock() {
        let mut chunker = Chunker::default();
        run(&mut chunker, &[(Some(0), Packet::Silence(100))]);
        chunker.reset();
        let packet = ramp(0, CHUNK_FRAMES);
        let chunks = run(
            &mut chunker,
            &[(None, Packet::Silence(5)), (Some(50_000), Packet::Audio(&packet))],
        );
        assert_eq!(chunks, [(50_000, packet)]);
    }
}
