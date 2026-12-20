use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;

const WINDOW_US: u64 = 1_000_000;
const PER_WINDOW: usize = 5;

#[derive(Debug, Default)]
pub(crate) struct HandshakeLimiter {
    admitted: HashMap<IpAddr, VecDeque<u64>>,
}

impl HandshakeLimiter {
    pub(crate) fn admit(&mut self, now_us: u64, peer: IpAddr) -> bool {
        let recent = self.admitted.entry(peer).or_default();
        while recent.front().is_some_and(|&at_us| at_us + WINDOW_US <= now_us) {
            recent.pop_front();
        }
        let admitted = recent.len() < PER_WINDOW;
        if admitted {
            recent.push_back(now_us);
        }
        admitted
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    const ALICE: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 7));
    const BOB: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 8));

    #[test]
    fn five_handshakes_a_second_pass_and_the_sixth_is_limited() {
        let mut limiter = HandshakeLimiter::default();
        let outcomes: Vec<bool> = (0..6).map(|i| limiter.admit(i * 100_000, ALICE)).collect();
        assert_eq!(outcomes, [true, true, true, true, true, false]);
    }

    #[test]
    fn the_window_slides_so_a_retry_one_second_later_passes() {
        let mut limiter = HandshakeLimiter::default();
        for _ in 0..5 {
            assert!(limiter.admit(0, ALICE));
        }
        assert!(!limiter.admit(999_999, ALICE));
        assert!(limiter.admit(1_000_000, ALICE));
    }

    #[test]
    fn each_peer_has_its_own_budget() {
        let mut limiter = HandshakeLimiter::default();
        for _ in 0..5 {
            limiter.admit(0, ALICE);
        }
        assert!(!limiter.admit(1, ALICE));
        assert!(limiter.admit(1, BOB));
    }
}
