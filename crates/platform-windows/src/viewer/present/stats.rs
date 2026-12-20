use std::time::Duration;

use openremote_media::PresentStats;

const SAMPLES: usize = 512;

#[derive(Debug, Default)]
pub(crate) struct Meter {
    decode: Samples,
    present: Samples,
    shown: u32,
    superseded: u32,
    backlog_max: u32,
}

impl Meter {
    pub(crate) fn decoded(&mut self, took: Duration) {
        self.decode.push(took);
    }

    pub(crate) fn shown(&mut self, waited: Duration) {
        self.present.push(waited);
        self.shown = self.shown.saturating_add(1);
    }

    pub(crate) fn superseded(&mut self) {
        self.superseded = self.superseded.saturating_add(1);
    }

    pub(crate) fn backlog(&mut self, waiting: usize) {
        self.backlog_max = self.backlog_max.max(u32::try_from(waiting).unwrap_or(u32::MAX));
    }

    pub(crate) fn take(&mut self) -> PresentStats {
        let stats = PresentStats {
            decode_us_p50: self.decode.median_us(),
            present_us_p50: self.present.median_us(),
            frames_shown: self.shown,
            frames_superseded: self.superseded,
            decode_backlog_max: self.backlog_max,
        };
        *self = Self::default();
        stats
    }
}

#[derive(Debug, Default)]
struct Samples {
    micros: Vec<u32>,
    next: usize,
}

impl Samples {
    fn push(&mut self, value: Duration) {
        let micros = u32::try_from(value.as_micros()).unwrap_or(u32::MAX);
        if self.micros.len() < SAMPLES {
            self.micros.push(micros);
        } else if let Some(slot) = self.micros.get_mut(self.next) {
            *slot = micros;
        }
        self.next = (self.next + 1) % SAMPLES;
    }

    fn median_us(&mut self) -> u32 {
        if self.micros.is_empty() {
            return 0;
        }
        let middle = self.micros.len() / 2;
        *self.micros.select_nth_unstable(middle).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn millis(values: &[u64]) -> Vec<Duration> {
        values.iter().map(|&value| Duration::from_millis(value)).collect()
    }

    #[test]
    fn an_idle_window_reports_zeroes() {
        assert_eq!(Meter::default().take(), PresentStats::default());
    }

    #[test]
    fn the_window_reports_medians_and_counts_then_starts_over() {
        let mut meter = Meter::default();
        for took in millis(&[9, 2, 4]) {
            meter.decoded(took);
        }
        for waited in millis(&[8, 1]) {
            meter.shown(waited);
        }
        meter.superseded();
        meter.backlog(3);
        meter.backlog(1);
        assert_eq!(
            meter.take(),
            PresentStats {
                decode_us_p50: 4_000,
                present_us_p50: 8_000,
                frames_shown: 2,
                frames_superseded: 1,
                decode_backlog_max: 3,
            }
        );
        assert_eq!(meter.take(), PresentStats::default());
    }

    #[test]
    fn a_long_window_keeps_only_the_latest_samples() {
        let mut meter = Meter::default();
        for _ in 0..SAMPLES {
            meter.decoded(Duration::from_millis(50));
        }
        for _ in 0..SAMPLES {
            meter.decoded(Duration::from_millis(3));
        }
        assert_eq!(meter.take().decode_us_p50, 3_000);
    }
}
