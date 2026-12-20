use std::collections::VecDeque;

use super::profile::{PathProfile, RateLimit};
use super::rng::SplitMix64;

pub const MAX_UDP_PAYLOAD: usize = 1232;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fate {
    Arrives(u64),
    Oversized,
    Overflowed,
    Lost,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkStats {
    pub sent: u64,
    pub delivered: u64,
    pub lost: u64,
    pub overflowed: u64,
    pub oversized: u64,
}

impl LinkStats {
    fn count(&mut self, fate: Fate) {
        self.sent += 1;
        let counter = match fate {
            Fate::Arrives(_) => &mut self.delivered,
            Fate::Oversized => &mut self.oversized,
            Fate::Overflowed => &mut self.overflowed,
            Fate::Lost => &mut self.lost,
        };
        *counter += 1;
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Link {
    path: PathProfile,
    rng: SplitMix64,
    shaper: Shaper,
    in_order_until_us: u64,
    stats: LinkStats,
}

struct Draw {
    lost: bool,
    jitter_us: u64,
    held_back: bool,
}

impl Link {
    pub(crate) const fn new(path: PathProfile, seed: u64) -> Self {
        Self {
            path,
            rng: SplitMix64::new(seed),
            shaper: Shaper::IDLE,
            in_order_until_us: 0,
            stats: LinkStats {
                sent: 0,
                delivered: 0,
                lost: 0,
                overflowed: 0,
                oversized: 0,
            },
        }
    }

    pub(crate) const fn stats(&self) -> LinkStats {
        self.stats
    }

    pub(crate) fn switch(&mut self, path: PathProfile) {
        self.path = path;
        self.shaper = Shaper::IDLE;
        self.in_order_until_us = 0;
    }

    pub(crate) fn transmit(&mut self, now_us: u64, len: usize) -> Fate {
        let draw = Draw {
            lost: self.rng.chance(self.path.loss),
            jitter_us: self.rng.up_to(self.path.jitter_us),
            held_back: self.rng.chance(self.path.reorder),
        };
        let fate = self.fate(now_us, len, &draw);
        self.stats.count(fate);
        fate
    }

    fn fate(&mut self, now_us: u64, len: usize, draw: &Draw) -> Fate {
        if len > MAX_UDP_PAYLOAD {
            return Fate::Oversized;
        }
        let Some(departs_us) = self.shaper.admit(now_us, len, self.path.rate) else {
            return Fate::Overflowed;
        };
        if draw.lost {
            return Fate::Lost;
        }
        let arrives_us = departs_us + self.path.latency_us + draw.jitter_us;
        if draw.held_back {
            return Fate::Arrives(arrives_us + self.path.reorder_delay_us);
        }
        self.in_order_until_us = self.in_order_until_us.max(arrives_us);
        Fate::Arrives(self.in_order_until_us)
    }
}

#[derive(Debug, Clone)]
struct Shaper {
    full_at_ns: u64,
    last_departure_ns: u64,
    backlog: VecDeque<(u64, usize)>,
    backlog_bytes: usize,
}

impl Shaper {
    const IDLE: Self = Self {
        full_at_ns: 0,
        last_departure_ns: 0,
        backlog: VecDeque::new(),
        backlog_bytes: 0,
    };

    fn admit(&mut self, sent_us: u64, len: usize, rate: Option<RateLimit>) -> Option<u64> {
        let Some(rate) = rate else {
            return Some(sent_us);
        };
        let now_ns = sent_us.saturating_mul(1_000);
        self.drain(now_ns);
        if self.backlog_bytes + len > rate.queue_bytes {
            return None;
        }
        let departs_ns = now_ns
            .max(self.tokens_ready_ns(len, rate))
            .max(self.last_departure_ns);
        self.full_at_ns = self
            .full_at_ns
            .max(departs_ns)
            .saturating_add(rate.transmit_ns(len));
        self.last_departure_ns = departs_ns;
        if departs_ns > now_ns {
            self.backlog.push_back((departs_ns, len));
            self.backlog_bytes += len;
        }
        Some(departs_ns.div_ceil(1_000))
    }

    fn tokens_ready_ns(&self, len: usize, rate: RateLimit) -> u64 {
        match rate.burst_bytes.checked_sub(len) {
            Some(spare) => self.full_at_ns.saturating_sub(rate.transmit_ns(spare)),
            None => self
                .full_at_ns
                .saturating_add(rate.transmit_ns(len - rate.burst_bytes)),
        }
    }

    fn drain(&mut self, now_ns: u64) {
        while let Some(&(departs_ns, len)) = self.backlog.front() {
            if departs_ns > now_ns {
                break;
            }
            self.backlog.pop_front();
            self.backlog_bytes -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrivals(link: &mut Link, sends: impl IntoIterator<Item = (u64, usize)>) -> Vec<Fate> {
        sends
            .into_iter()
            .map(|(now_us, len)| link.transmit(now_us, len))
            .collect()
    }

    fn arrival_times(fates: &[Fate]) -> Vec<u64> {
        fates
            .iter()
            .filter_map(|fate| match fate {
                Fate::Arrives(at_us) => Some(*at_us),
                _ => None,
            })
            .collect()
    }

    fn capped(bits_per_second: u64, burst_bytes: usize, queue_bytes: usize) -> PathProfile {
        PathProfile {
            rate: Some(RateLimit {
                bits_per_second,
                burst_bytes,
                queue_bytes,
            }),
            ..PathProfile::IDEAL
        }
    }

    #[test]
    fn an_ideal_path_delivers_every_datagram_at_once() {
        let mut link = Link::new(PathProfile::IDEAL, 1);
        let fates = arrivals(&mut link, (0..100).map(|i| (i * 10, 1_000)));
        assert_eq!(
            arrival_times(&fates),
            (0..100).map(|i| i * 10).collect::<Vec<_>>()
        );
    }

    #[test]
    fn five_percent_loss_drops_within_half_a_point_of_five_percent() {
        let mut link = Link::new(
            PathProfile {
                loss: 0.05,
                ..PathProfile::IDEAL
            },
            7,
        );
        arrivals(&mut link, (0..20_000).map(|i| (i, 1_000)));
        let stats = link.stats();
        assert_eq!(stats.sent, 20_000);
        assert!((900..=1_100).contains(&stats.lost), "lost {}", stats.lost);
        assert_eq!(stats.delivered + stats.lost, stats.sent);
    }

    #[test]
    fn the_same_seed_repeats_the_same_fates_and_another_seed_does_not() {
        let path = PathProfile {
            loss: 0.2,
            jitter_us: 3_000,
            reorder: 0.1,
            reorder_delay_us: 5_000,
            ..PathProfile::IDEAL
        };
        let run = |seed| arrivals(&mut Link::new(path, seed), (0..500).map(|i| (i * 100, 1_200)));
        assert_eq!(run(11), run(11));
        assert_ne!(run(11), run(12));
    }

    #[test]
    fn latency_and_jitter_stay_within_bounds_and_keep_order() {
        let path = PathProfile {
            latency_us: 20_000,
            jitter_us: 5_000,
            ..PathProfile::IDEAL
        };
        let mut link = Link::new(path, 3);
        let sends: Vec<u64> = (0..1_000).map(|i| i * 200).collect();
        let times = arrival_times(&arrivals(&mut link, sends.iter().map(|&at| (at, 1_000))));
        let delays: Vec<u64> = times
            .iter()
            .zip(&sends)
            .map(|(arrived, sent)| arrived - sent)
            .collect();
        assert!(delays.iter().all(|delay| (20_000..=25_000).contains(delay)));
        assert!(delays.iter().any(|&delay| delay != delays[0]));
        assert!(times.is_sorted());
    }

    #[test]
    fn reordering_holds_datagrams_back_so_later_ones_overtake_them() {
        let path = PathProfile {
            latency_us: 1_000,
            reorder: 0.1,
            reorder_delay_us: 5_000,
            ..PathProfile::IDEAL
        };
        let mut link = Link::new(path, 5);
        let times = arrival_times(&arrivals(&mut link, (0..1_000).map(|i| (i * 100, 1_000))));
        let overtaken = times.windows(2).filter(|pair| pair[1] < pair[0]).count();
        assert!((70..=130).contains(&overtaken), "overtaken {overtaken}");
    }

    #[test]
    fn datagrams_larger_than_the_tailscale_payload_are_dropped() {
        let mut link = Link::new(PathProfile::IDEAL, 1);
        assert_eq!(link.transmit(0, MAX_UDP_PAYLOAD), Fate::Arrives(0));
        assert_eq!(link.transmit(0, MAX_UDP_PAYLOAD + 1), Fate::Oversized);
        assert_eq!(link.stats().oversized, 1);
    }

    #[test]
    fn a_bandwidth_cap_paces_departures_at_the_configured_rate() {
        let mut link = Link::new(capped(8_000_000, 1_000, 1 << 20), 1);
        let times = arrival_times(&arrivals(&mut link, (0..100).map(|_| (0, 1_000))));
        assert_eq!(times.len(), 100);
        assert_eq!(times[0], 0);
        assert!(times.windows(2).all(|pair| pair[1] - pair[0] == 1_000));
    }

    #[test]
    fn the_burst_allowance_lets_its_bytes_through_at_once() {
        let mut link = Link::new(capped(8_000_000, 3_000, 1 << 20), 1);
        let times = arrival_times(&arrivals(&mut link, (0..4).map(|_| (0, 1_000))));
        assert_eq!(times, vec![0, 0, 0, 1_000]);
    }

    #[test]
    fn a_full_queue_drops_the_tail_until_it_drains() {
        let mut link = Link::new(capped(8_000_000, 1_000, 5_000), 1);
        let fates = arrivals(&mut link, (0..20).map(|_| (0, 1_000)));
        assert_eq!(arrival_times(&fates), vec![0, 1_000, 2_000, 3_000, 4_000, 5_000]);
        assert!(fates[6..].iter().all(|fate| *fate == Fate::Overflowed));
        assert_eq!(link.stats().overflowed, 14);
        assert_eq!(link.transmit(6_000, 1_000), Fate::Arrives(6_000));
    }

    #[test]
    fn switching_the_path_changes_only_datagrams_sent_afterwards() {
        let mut link = Link::new(
            PathProfile {
                latency_us: 40_000,
                ..PathProfile::IDEAL
            },
            1,
        );
        assert_eq!(link.transmit(0, 100), Fate::Arrives(40_000));
        link.switch(PathProfile {
            latency_us: 2_000,
            ..PathProfile::IDEAL
        });
        assert_eq!(link.transmit(1_000, 100), Fate::Arrives(3_000));
        link.switch(PathProfile {
            loss: 1.0,
            ..PathProfile::IDEAL
        });
        assert_eq!(link.transmit(2_000, 100), Fate::Lost);
        assert_eq!(link.stats().sent, 3);
    }
}
