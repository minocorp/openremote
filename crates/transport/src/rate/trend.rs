use std::collections::VecDeque;

const GROUP_SPAN_US: u64 = 5_000;
const WINDOW: usize = 20;
const SMOOTHING: f64 = 0.9;
const TREND_GAIN: f64 = 4.0;
const MAX_DELTAS: u32 = 60;
const INITIAL_THRESHOLD_MS: f64 = 12.5;
const MIN_THRESHOLD_MS: f64 = 6.0;
const MAX_THRESHOLD_MS: f64 = 600.0;
const THRESHOLD_UP: f64 = 0.0087;
const THRESHOLD_DOWN: f64 = 0.039;
const THRESHOLD_OUTLIER_MS: f64 = 15.0;
const MAX_THRESHOLD_STEP_MS: f64 = 100.0;
const OVERUSE_MS: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trend {
    Flat,
    NearThreshold,
    Overuse,
    Underuse,
}

#[derive(Debug, Clone, Copy)]
struct Group {
    first_send: u64,
    last_send: u64,
    last_arrival: u64,
}

impl Group {
    const fn new(send_us: u64, arrival_us: u64) -> Self {
        Self {
            first_send: send_us,
            last_send: send_us,
            last_arrival: arrival_us,
        }
    }
}

#[derive(Debug)]
pub(crate) struct TrendFilter {
    current: Option<Group>,
    previous: Option<Group>,
    origin_us: Option<u64>,
    accumulated_ms: f64,
    smoothed_ms: f64,
    samples: VecDeque<(f64, f64)>,
    deltas: u32,
    threshold_ms: f64,
    threshold_updated_ms: Option<f64>,
    overuse_ms: Option<f64>,
    overuse_count: u32,
    previous_trend: f64,
    trend: Trend,
}

impl TrendFilter {
    pub(crate) fn new() -> Self {
        Self {
            current: None,
            previous: None,
            origin_us: None,
            accumulated_ms: 0.0,
            smoothed_ms: 0.0,
            samples: VecDeque::with_capacity(WINDOW + 1),
            deltas: 0,
            threshold_ms: INITIAL_THRESHOLD_MS,
            threshold_updated_ms: None,
            overuse_ms: None,
            overuse_count: 0,
            previous_trend: 0.0,
            trend: Trend::Flat,
        }
    }

    pub(crate) const fn trend(&self) -> Trend {
        self.trend
    }

    pub(crate) fn add(&mut self, send_us: u64, arrival_us: u64) {
        let Some(group) = &mut self.current else {
            self.current = Some(Group::new(send_us, arrival_us));
            return;
        };
        if send_us < group.first_send {
            return;
        }
        if send_us - group.first_send <= GROUP_SPAN_US {
            group.last_send = group.last_send.max(send_us);
            group.last_arrival = group.last_arrival.max(arrival_us);
            return;
        }
        let finished = *group;
        *group = Group::new(send_us, arrival_us);
        if let Some(previous) = self.previous.replace(finished) {
            self.compare(previous, finished);
        }
    }

    fn compare(&mut self, previous: Group, current: Group) {
        let send_delta_ms = ms_between(previous.last_send, current.last_send);
        let arrival_delta_ms = ms_between(previous.last_arrival, current.last_arrival);
        let origin_us = *self.origin_us.get_or_insert(current.last_arrival);
        let at_ms = ms_between(origin_us, current.last_arrival);
        self.deltas = self.deltas.saturating_add(1);
        self.accumulated_ms += arrival_delta_ms - send_delta_ms;
        self.smoothed_ms = SMOOTHING * self.smoothed_ms + (1.0 - SMOOTHING) * self.accumulated_ms;
        self.samples.push_back((at_ms, self.smoothed_ms));
        if self.samples.len() > WINDOW {
            self.samples.pop_front();
        }
        if self.samples.len() == WINDOW {
            let modified = slope(&self.samples) * f64::from(self.deltas.min(MAX_DELTAS)) * TREND_GAIN;
            self.detect(modified, send_delta_ms, at_ms);
        }
    }

    fn detect(&mut self, modified: f64, send_delta_ms: f64, now_ms: f64) {
        if modified > self.threshold_ms {
            let elapsed_ms = self
                .overuse_ms
                .map_or(send_delta_ms / 2.0, |ms| ms + send_delta_ms);
            self.overuse_ms = Some(elapsed_ms);
            self.overuse_count += 1;
            if elapsed_ms > OVERUSE_MS && self.overuse_count > 1 && modified >= self.previous_trend {
                self.overuse_ms = Some(0.0);
                self.overuse_count = 0;
                self.trend = Trend::Overuse;
            } else if self.trend != Trend::Overuse {
                self.trend = Trend::NearThreshold;
            }
        } else {
            self.overuse_ms = None;
            self.overuse_count = 0;
            self.trend = if modified < -self.threshold_ms {
                Trend::Underuse
            } else {
                Trend::Flat
            };
        }
        self.previous_trend = modified;
        self.adapt_threshold(modified, now_ms);
    }

    fn adapt_threshold(&mut self, modified: f64, now_ms: f64) {
        let last_ms = self.threshold_updated_ms.replace(now_ms).unwrap_or(now_ms);
        let magnitude = modified.abs();
        if magnitude > self.threshold_ms + THRESHOLD_OUTLIER_MS {
            return;
        }
        let gain = if magnitude < self.threshold_ms {
            THRESHOLD_DOWN
        } else {
            THRESHOLD_UP
        };
        let step_ms = (now_ms - last_ms).clamp(0.0, MAX_THRESHOLD_STEP_MS);
        self.threshold_ms = (self.threshold_ms + gain * (magnitude - self.threshold_ms) * step_ms)
            .clamp(MIN_THRESHOLD_MS, MAX_THRESHOLD_MS);
    }
}

fn slope(samples: &VecDeque<(f64, f64)>) -> f64 {
    let count = f64::from(u32::try_from(samples.len()).unwrap_or(u32::MAX));
    let mean_x = samples.iter().map(|&(x, _)| x).sum::<f64>() / count;
    let mean_y = samples.iter().map(|&(_, y)| y).sum::<f64>() / count;
    let (covariance, variance) = samples
        .iter()
        .fold((0.0, 0.0), |(covariance, variance), &(x, y)| {
            (
                covariance + (x - mean_x) * (y - mean_y),
                variance + (x - mean_x) * (x - mean_x),
            )
        });
    if variance > 0.0 {
        covariance / variance
    } else {
        0.0
    }
}

#[allow(clippy::cast_precision_loss)]
fn ms_between(from_us: u64, to_us: u64) -> f64 {
    (i128::from(to_us) - i128::from(from_us)) as f64 / 1_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(groups: u64, arrival_gap_us: u64) -> TrendFilter {
        let mut filter = TrendFilter::new();
        let mut arrival_us = 1_000_000;
        for group in 0..groups {
            let send_us = group * 10_000;
            filter.add(send_us, arrival_us);
            filter.add(send_us + 1_000, arrival_us + 1_000);
            arrival_us += arrival_gap_us;
        }
        filter
    }

    #[test]
    fn steady_delay_is_flat() {
        assert_eq!(run(100, 10_000).trend(), Trend::Flat);
    }

    #[test]
    fn a_growing_queue_is_overuse() {
        assert_eq!(run(100, 12_000).trend(), Trend::Overuse);
    }

    #[test]
    fn a_draining_queue_is_underuse() {
        assert_eq!(run(100, 8_000).trend(), Trend::Underuse);
    }

    #[test]
    fn nothing_is_concluded_before_the_window_fills() {
        assert_eq!(run(WINDOW as u64, 20_000).trend(), Trend::Flat);
        assert_eq!(run(WINDOW as u64 + 5, 20_000).trend(), Trend::Overuse);
    }

    #[test]
    fn packets_sent_within_five_milliseconds_form_one_group() {
        let mut filter = TrendFilter::new();
        for packet in 0..6 {
            filter.add(packet * 1_000, 50_000 + packet * 9_000);
        }
        assert_eq!(filter.deltas, 0);
        filter.add(6_000, 200_000);
        assert_eq!(filter.deltas, 0);
        filter.add(12_000, 210_000);
        assert_eq!(filter.deltas, 1);
    }

    #[test]
    fn crossing_the_threshold_holds_until_overuse_is_confirmed() {
        let mut filter = TrendFilter::new();
        filter.detect(filter.threshold_ms * 0.75, 10.0, 0.0);
        assert_eq!(filter.trend(), Trend::Flat);
        filter.detect(filter.threshold_ms * 1.5, 10.0, 10.0);
        assert_eq!(filter.trend(), Trend::NearThreshold);
        filter.detect(filter.threshold_ms * 2.0, 10.0, 20.0);
        assert_eq!(filter.trend(), Trend::Overuse);
        filter.detect(0.0, 10.0, 30.0);
        assert_eq!(filter.trend(), Trend::Flat);
    }

    #[test]
    fn the_threshold_stays_within_bounds() {
        let mut filter = TrendFilter::new();
        for step in 0..1_000 {
            filter.detect(0.0, 10.0, f64::from(step) * 100.0);
        }
        assert!((filter.threshold_ms - MIN_THRESHOLD_MS).abs() < 1e-9);
    }
}
