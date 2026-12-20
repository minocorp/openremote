use openremote_media::PresentStats;

const MAX_SAMPLES: usize = 1024;

#[derive(Debug, Default)]
pub(crate) struct StatsWindow {
    decode_us: Vec<u32>,
    present_us: Vec<u32>,
    shown: u32,
    superseded: u32,
    backlog_max: u32,
}

impl StatsWindow {
    pub(crate) fn decoded(&mut self, micros: u64) {
        push_bounded(&mut self.decode_us, micros);
    }

    pub(crate) fn shown(&mut self, micros: u64) {
        push_bounded(&mut self.present_us, micros);
        self.shown = self.shown.saturating_add(1);
    }

    pub(crate) fn superseded(&mut self) {
        self.superseded = self.superseded.saturating_add(1);
    }

    pub(crate) fn backlog(&mut self, waiting: usize) {
        self.backlog_max = self.backlog_max.max(u32::try_from(waiting).unwrap_or(u32::MAX));
    }

    pub(crate) fn take(&mut self) -> PresentStats {
        let window = std::mem::take(self);
        PresentStats {
            decode_us_p50: median(window.decode_us),
            present_us_p50: median(window.present_us),
            frames_shown: window.shown,
            frames_superseded: window.superseded,
            decode_backlog_max: window.backlog_max,
        }
    }
}

fn push_bounded(samples: &mut Vec<u32>, micros: u64) {
    if samples.len() < MAX_SAMPLES {
        samples.push(u32::try_from(micros).unwrap_or(u32::MAX));
    }
}

fn median(mut samples: Vec<u32>) -> u32 {
    samples.sort_unstable();
    samples.get(samples.len() / 2).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_window_reports_zeroes() {
        assert_eq!(StatsWindow::default().take(), PresentStats::default());
    }

    #[test]
    fn medians_counts_and_supersessions_cover_the_window_since_the_last_take() {
        let mut window = StatsWindow::default();
        for micros in [900, 3_000, 1_200] {
            window.decoded(micros);
        }
        window.shown(4_000);
        window.shown(2_000);
        window.superseded();
        window.backlog(3);
        window.backlog(1);
        assert_eq!(
            window.take(),
            PresentStats {
                decode_us_p50: 1_200,
                present_us_p50: 4_000,
                frames_shown: 2,
                frames_superseded: 1,
                decode_backlog_max: 3,
            }
        );
        assert_eq!(window.take(), PresentStats::default());
    }

    #[test]
    fn a_window_that_is_never_taken_stops_growing() {
        let mut window = StatsWindow::default();
        for micros in 0..5_000 {
            window.decoded(micros);
        }
        assert_eq!(window.decode_us.len(), MAX_SAMPLES);
    }

    #[test]
    fn durations_beyond_u32_saturate() {
        let mut window = StatsWindow::default();
        window.decoded(u64::MAX);
        assert_eq!(window.take().decode_us_p50, u32::MAX);
    }
}
