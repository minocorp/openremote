#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RateTargets {
    pub(crate) bitrate: u64,
    pub(crate) buffer: u64,
    pub(crate) fps: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RateControl {
    bitrate: u32,
    fps: u32,
    pending: bool,
}

impl RateControl {
    pub(crate) const fn new(bitrate: u32, fps: u32) -> Self {
        Self {
            bitrate,
            fps,
            pending: false,
        }
    }

    pub(crate) fn set_bitrate(&mut self, bitrate: u32) {
        self.pending |= bitrate != self.bitrate;
        self.bitrate = bitrate;
    }

    pub(crate) fn set_fps(&mut self, fps: u32) {
        self.pending |= fps != self.fps;
        self.fps = fps;
    }

    pub(crate) const fn pending(&self) -> bool {
        self.pending
    }

    pub(crate) const fn applied(&mut self) {
        self.pending = false;
    }

    pub(crate) fn targets(&self) -> RateTargets {
        let fps = self.fps.max(1);
        let bitrate = u64::from(self.bitrate.max(1));
        RateTargets {
            bitrate,
            buffer: (bitrate / u64::from(fps)).max(1),
            fps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buffer_holds_exactly_one_frame_at_the_average_bitrate() {
        let cases = [
            (20_000_000, 60, 333_333),
            (8_000_000, 30, 266_666),
            (1_000, 0, 1_000),
            (0, 60, 1),
        ];
        for (bitrate, fps, buffer) in cases {
            let targets = RateControl::new(bitrate, fps).targets();
            assert_eq!(targets.buffer, buffer, "{bitrate} bps at {fps} fps");
            assert_eq!(targets.bitrate, u64::from(bitrate.max(1)));
            assert_eq!(targets.fps, fps.max(1));
        }
    }

    #[test]
    fn a_change_is_pending_until_applied() {
        let mut rate = RateControl::new(10_000_000, 60);
        assert!(!rate.pending());
        rate.set_bitrate(12_000_000);
        assert!(rate.pending());
        rate.applied();
        assert!(!rate.pending());
        rate.set_fps(30);
        assert!(rate.pending());
        assert_eq!(rate.targets().buffer, 400_000);
    }

    #[test]
    fn setting_the_same_values_again_changes_nothing() {
        let mut rate = RateControl::new(10_000_000, 60);
        rate.set_bitrate(10_000_000);
        rate.set_fps(60);
        assert!(!rate.pending());
    }
}
