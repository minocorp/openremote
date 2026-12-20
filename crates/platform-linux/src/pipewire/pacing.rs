#[derive(Debug, Default)]
pub(super) struct FramePacer {
    last_admitted_us: Option<u64>,
}

impl FramePacer {
    pub(super) fn admit(&mut self, now_us: u64, fps: u32) -> bool {
        let interval_us = 1_000_000 / u64::from(fps.max(1));
        let earliest_gap_us = interval_us - interval_us / 4;
        let too_early = self
            .last_admitted_us
            .is_some_and(|last| now_us >= last && now_us - last < earliest_gap_us);
        if !too_early {
            self.last_admitted_us = Some(now_us);
        }
        !too_early
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_frame_always_gets_through() {
        assert!(FramePacer::default().admit(5, 60));
    }

    #[test]
    fn frames_arriving_faster_than_the_rate_are_dropped() {
        let mut pacer = FramePacer::default();
        let admitted: Vec<bool> = (0..6).map(|step| pacer.admit(step * 8_333, 60)).collect();
        assert_eq!(admitted, [true, false, true, false, true, false]);
    }

    #[test]
    fn a_frame_a_full_interval_later_gets_through() {
        let mut pacer = FramePacer::default();
        assert!(pacer.admit(0, 30));
        assert!(!pacer.admit(20_000, 30));
        assert!(pacer.admit(33_333, 30));
    }

    #[test]
    fn a_slightly_early_frame_is_not_mistaken_for_a_burst() {
        let mut pacer = FramePacer::default();
        assert!(pacer.admit(0, 60));
        assert!(pacer.admit(13_000, 60));
        assert!(pacer.admit(27_000, 60));
    }

    #[test]
    fn dropped_frames_do_not_move_the_reference_point() {
        let mut pacer = FramePacer::default();
        assert!(pacer.admit(0, 10));
        assert!(!pacer.admit(50_000, 10));
        assert!(!pacer.admit(74_000, 10));
        assert!(pacer.admit(75_000, 10));
    }

    #[test]
    fn a_later_frame_always_gets_through_however_long_the_wait() {
        let mut pacer = FramePacer::default();
        assert!(pacer.admit(0, 1));
        assert!(!pacer.admit(100, 1));
        assert!(pacer.admit(u64::MAX, 1));
    }

    #[test]
    fn raising_the_rate_takes_effect_on_the_next_frame() {
        let mut pacer = FramePacer::default();
        assert!(pacer.admit(0, 10));
        assert!(!pacer.admit(20_000, 10));
        assert!(pacer.admit(20_000, 60));
    }

    #[test]
    fn a_rate_of_zero_is_treated_as_one_frame_per_second() {
        let mut pacer = FramePacer::default();
        assert!(pacer.admit(0, 0));
        assert!(!pacer.admit(500_000, 0));
        assert!(pacer.admit(800_000, 0));
    }

    #[test]
    fn a_clock_that_went_backwards_does_not_stall_the_stream() {
        let mut pacer = FramePacer::default();
        assert!(pacer.admit(1_000_000, 60));
        assert!(pacer.admit(10, 60));
    }
}
