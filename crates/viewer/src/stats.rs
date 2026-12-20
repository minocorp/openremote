use std::collections::VecDeque;

use openremote_tailnet::Route;

pub const STATS_CAPACITY: usize = 600;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LatencySplit {
    pub host_us: u64,
    pub network_us: u64,
    pub decode_us: u64,
    pub present_us: u64,
}

impl LatencySplit {
    pub fn total_us(self) -> u64 {
        self.host_us + self.network_us + self.decode_us + self.present_us
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatsSample {
    pub at_us: u64,
    pub rtt_us: u64,
    pub path: Option<Route>,
    pub bitrate_bps: u64,
    pub fps: u32,
    pub loss_permille: u32,
    pub latency: Option<LatencySplit>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatsRing {
    samples: VecDeque<StatsSample>,
}

impl StatsRing {
    pub fn push(&mut self, sample: StatsSample) {
        if self.samples.len() == STATS_CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub fn samples(&self) -> Vec<StatsSample> {
        self.samples.iter().copied().collect()
    }

    pub fn latest(&self) -> Option<StatsSample> {
        self.samples.back().copied()
    }
}

#[derive(Debug, Default)]
pub(crate) struct Meter {
    bytes: u64,
    frames: u32,
    received: u32,
    base_tseq: Option<u32>,
    highest_tseq: Option<u32>,
    delays: Vec<(u64, u64)>,
}

impl Meter {
    pub(crate) fn datagram(&mut self, tseq: u32, len: usize) {
        self.bytes += u64::try_from(len).unwrap_or(u64::MAX);
        let newer = self
            .highest_tseq
            .is_none_or(|highest| ahead(highest, tseq).is_some_and(|ahead| ahead > 0));
        if newer {
            self.highest_tseq = Some(tseq);
        }
        if self
            .base_tseq
            .is_none_or(|base| ahead(base, tseq).is_some_and(|ahead| ahead > 0))
        {
            self.received += 1;
        }
    }

    pub(crate) fn frame(&mut self, delay: Option<(u64, u64)>) {
        self.frames += 1;
        self.delays.extend(delay);
    }

    pub(crate) fn sample(&mut self, at_us: u64, window_us: u64) -> StatsSample {
        let expected = match (self.base_tseq, self.highest_tseq) {
            (Some(base), Some(highest)) => highest.wrapping_sub(base),
            (None, Some(_)) => self.received,
            _ => 0,
        };
        let lost = expected.saturating_sub(self.received);
        let loss_permille = (lost * 1_000).checked_div(expected).unwrap_or(0);
        let (host_us, network_us) = medians(&self.delays);
        let sample = StatsSample {
            at_us,
            bitrate_bps: self.bytes * 8 * 1_000_000 / window_us.max(1),
            fps: self.frames,
            loss_permille,
            latency: host_us.zip(network_us).map(|(host_us, network_us)| LatencySplit {
                host_us,
                network_us,
                ..LatencySplit::default()
            }),
            ..StatsSample::default()
        };
        *self = Self {
            base_tseq: self.highest_tseq,
            highest_tseq: self.highest_tseq,
            ..Self::default()
        };
        sample
    }
}

fn ahead(from: u32, to: u32) -> Option<u32> {
    let distance = to.wrapping_sub(from);
    (distance < u32::MAX / 2).then_some(distance)
}

fn medians(delays: &[(u64, u64)]) -> (Option<u64>, Option<u64>) {
    let middle = delays.len() / 2;
    let mut host: Vec<u64> = delays.iter().map(|&(host, _)| host).collect();
    let mut network: Vec<u64> = delays.iter().map(|&(_, network)| network).collect();
    host.sort_unstable();
    network.sort_unstable();
    (host.get(middle).copied(), network.get(middle).copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_keeps_the_most_recent_ten_minutes() {
        let mut ring = StatsRing::default();
        for at_us in 0..700 {
            ring.push(StatsSample {
                at_us,
                ..StatsSample::default()
            });
        }
        let samples = ring.samples();
        assert_eq!(samples.len(), STATS_CAPACITY);
        assert_eq!(samples[0].at_us, 100);
        assert_eq!(ring.latest().map(|sample| sample.at_us), Some(699));
    }

    #[test]
    fn a_second_of_traffic_becomes_bitrate_fps_and_loss() {
        let mut meter = Meter::default();
        meter.datagram(0, 1_000);
        meter.sample(0, 1_000_000);
        for tseq in (1..=100).filter(|tseq| tseq % 10 != 5) {
            meter.datagram(tseq, 1_000);
        }
        for host in [3_000, 1_000, 2_000] {
            meter.frame(Some((host, host * 10)));
        }
        meter.frame(None);
        let sample = meter.sample(1_000_000, 1_000_000);
        assert_eq!(sample.bitrate_bps, 90 * 1_000 * 8);
        assert_eq!(sample.fps, 4);
        assert_eq!(sample.loss_permille, 100);
        assert_eq!(
            sample.latency,
            Some(LatencySplit {
                host_us: 2_000,
                network_us: 20_000,
                decode_us: 0,
                present_us: 0
            })
        );
        assert_eq!(sample.latency.map(LatencySplit::total_us), Some(22_000));
    }

    #[test]
    fn reordered_and_repeated_datagrams_do_not_count_as_new() {
        let mut meter = Meter::default();
        meter.datagram(10, 1);
        meter.sample(0, 1_000_000);
        meter.datagram(12, 1);
        meter.datagram(11, 1);
        meter.datagram(9, 1);
        let sample = meter.sample(1, 1_000_000);
        assert_eq!(sample.loss_permille, 0);
    }

    #[test]
    fn a_quiet_second_has_no_loss_and_no_latency() {
        let mut meter = Meter::default();
        let sample = meter.sample(1, 1_000_000);
        assert_eq!((sample.loss_permille, sample.fps, sample.latency), (0, 0, None));
    }
}
