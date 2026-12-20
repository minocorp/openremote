use opus_rs::{Application, OpusEncoder};

use crate::error::HostError;

const SAMPLE_RATE: i32 = 48_000;
const CHANNELS: usize = 2;
const FRAME: usize = 480;
const BITRATE_BPS: i32 = 128_000;
const MAX_PACKET: usize = 1_275;

pub(crate) struct OpusPacketizer {
    encoder: OpusEncoder,
    pending: Vec<f32>,
    pending_capture_us: u64,
}

impl std::fmt::Debug for OpusPacketizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpusPacketizer")
            .field("pending", &self.pending.len())
            .finish_non_exhaustive()
    }
}

impl OpusPacketizer {
    pub(crate) fn new() -> Result<Self, HostError> {
        let mut encoder = OpusEncoder::new(SAMPLE_RATE, CHANNELS, Application::RestrictedLowDelay)
            .map_err(HostError::Audio)?;
        encoder.bitrate_bps = BITRATE_BPS;
        Ok(Self {
            encoder,
            pending: Vec::with_capacity(FRAME * CHANNELS),
            pending_capture_us: 0,
        })
    }

    pub(crate) fn push(&mut self, capture_us: u64, samples: &[f32], mut emit: impl FnMut(u64, Vec<u8>)) {
        let block = FRAME * CHANNELS;
        let mut offset = 0;
        while offset < samples.len() {
            if self.pending.is_empty() {
                self.pending_capture_us = capture_us + frames_us(offset / CHANNELS);
            }
            let take = (block - self.pending.len()).min(samples.len() - offset);
            self.pending.extend_from_slice(&samples[offset..offset + take]);
            offset += take;
            if self.pending.len() == block {
                let mut packet = vec![0; MAX_PACKET];
                if let Ok(len) = self.encoder.encode(&self.pending, FRAME, &mut packet) {
                    packet.truncate(len);
                    emit(self.pending_capture_us, packet);
                }
                self.pending.clear();
            }
        }
    }
}

fn frames_us(frames: usize) -> u64 {
    u64::try_from(frames).unwrap_or(u64::MAX) * 1_000_000 / 48_000
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let phase = f32::from(u16::try_from(i % 48).unwrap()) / 48.0 * std::f32::consts::TAU;
                [phase.sin() * 0.25, phase.sin() * 0.25]
            })
            .collect()
    }

    #[test]
    fn ten_milliseconds_of_stereo_become_one_opus_packet() {
        let mut packetizer = OpusPacketizer::new().unwrap();
        let mut packets = Vec::new();
        packetizer.push(5_000, &tone(480), |capture_us, packet| {
            packets.push((capture_us, packet));
        });
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].0, 5_000);
        assert!(!packets[0].1.is_empty() && packets[0].1.len() <= MAX_PACKET);
    }

    #[test]
    fn uneven_chunks_are_regrouped_into_ten_millisecond_packets_with_their_capture_time() {
        let mut packetizer = OpusPacketizer::new().unwrap();
        let mut times = Vec::new();
        let audio = tone(1_200);
        packetizer.push(0, &audio[..600], |capture_us, _| times.push(capture_us));
        assert_eq!(times, [] as [u64; 0]);
        packetizer.push(6_250, &audio[600..], |capture_us, _| times.push(capture_us));
        assert_eq!(times, [0, 10_000]);
    }
}
