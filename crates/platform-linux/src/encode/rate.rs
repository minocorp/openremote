const MIN_BITRATE: u32 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RateControl {
    pub(super) bitrate: u32,
    pub(super) vbv_bits: u32,
}

impl RateControl {
    pub(super) fn new(bitrate: u32, fps: u32) -> Self {
        let bitrate = bitrate.max(MIN_BITRATE);
        Self {
            bitrate,
            vbv_bits: (bitrate / fps.max(1)).max(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vbv_buffer_holds_exactly_one_frame_at_the_average_rate() {
        let rate = RateControl::new(60_000_000, 60);
        assert_eq!(rate.bitrate, 60_000_000);
        assert_eq!(rate.vbv_bits, 1_000_000);
    }

    #[test]
    fn a_higher_frame_rate_shrinks_the_buffer() {
        assert!(RateControl::new(20_000_000, 120).vbv_bits < RateControl::new(20_000_000, 30).vbv_bits);
    }

    #[test]
    fn absurd_inputs_stay_usable() {
        let rate = RateControl::new(0, 0);
        assert_eq!(rate.bitrate, MIN_BITRATE);
        assert_eq!(rate.vbv_bits, MIN_BITRATE);
    }
}
