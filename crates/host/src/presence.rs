const PULSE_US: u64 = 800_000;

#[derive(Debug, Default)]
pub(crate) struct InputPulse {
    seq: u64,
    last_us: Option<u64>,
    pending: bool,
}

impl InputPulse {
    pub(crate) const fn seq(&self) -> u64 {
        self.seq
    }

    pub(crate) fn input(&mut self, now_us: u64) {
        self.pending = true;
        self.tick(now_us);
    }

    pub(crate) fn tick(&mut self, now_us: u64) {
        if self.pending && self.last_us.is_none_or(|last_us| now_us >= last_us + PULSE_US) {
            self.seq += 1;
            self.last_us = Some(now_us);
            self.pending = false;
        }
    }

    pub(crate) fn deadline(&self) -> Option<u64> {
        self.pending
            .then(|| self.last_us.map(|last_us| last_us + PULSE_US))
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_input_bumps_at_once_and_later_ones_at_most_every_800_ms() {
        let mut pulse = InputPulse::default();
        pulse.input(1_000);
        assert_eq!(pulse.seq(), 1);
        pulse.input(1_000 + 100_000);
        pulse.input(1_000 + 500_000);
        assert_eq!(pulse.seq(), 1);
        assert_eq!(pulse.deadline(), Some(801_000));
        pulse.tick(800_999);
        assert_eq!(pulse.seq(), 1);
        pulse.tick(801_000);
        assert_eq!(pulse.seq(), 2);
        assert_eq!(pulse.deadline(), None);
    }

    #[test]
    fn quiet_input_after_the_gap_bumps_immediately() {
        let mut pulse = InputPulse::default();
        pulse.input(0);
        pulse.input(5_000_000);
        assert_eq!(pulse.seq(), 2);
        assert_eq!(pulse.deadline(), None);
    }
}
