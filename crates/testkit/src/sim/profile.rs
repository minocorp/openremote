#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathProfile {
    pub latency_us: u64,
    pub jitter_us: u64,
    pub loss: f64,
    pub reorder: f64,
    pub reorder_delay_us: u64,
    pub rate: Option<RateLimit>,
}

impl PathProfile {
    pub const IDEAL: Self = Self {
        latency_us: 0,
        jitter_us: 0,
        loss: 0.0,
        reorder: 0.0,
        reorder_delay_us: 0,
        rate: None,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimit {
    pub bits_per_second: u64,
    pub burst_bytes: usize,
    pub queue_bytes: usize,
}

impl RateLimit {
    pub(crate) fn transmit_ns(self, bytes: usize) -> u64 {
        let bit_nanos = u128::from(bytes as u64) * 8 * 1_000_000_000;
        u64::try_from(bit_nanos / u128::from(self.bits_per_second.max(1))).unwrap_or(u64::MAX)
    }
}
