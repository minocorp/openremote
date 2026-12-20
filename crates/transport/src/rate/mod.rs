mod ladder;
mod trend;

use openremote_proto::StateMachine;
use openremote_proto::datagram::Feedback;

use self::ladder::Ladder;
pub use self::ladder::{Quality, Scale};
use self::trend::{Trend, TrendFilter};
use crate::feedback::SendHistory;
use crate::window::Window;

const DEFAULT_START_BPS: u32 = 10_000_000;
const MIN_BPS: u32 = 500_000;
const MAX_BPS: u32 = 200_000_000;
const DATA_SAVER_BPS: u32 = 5_000_000;
const INCREASE_PER_SECOND: f64 = 1.08;
const RECEIVE_RATE_CEILING: f64 = 1.5;
const DECREASE_FACTOR: f64 = 0.85;
const LOSS_LIMIT: f64 = 0.05;
const MEASURE_WINDOW_US: u64 = 500_000;
const MIN_LOSS_SAMPLES: usize = 20;
const MIN_DECREASE_GAP_US: u64 = 100_000;
const MAX_INCREASE_STEP_US: u64 = 1_000_000;
const BACKLOG_LIMIT: u32 = 2;
const FEC_SRTT_US: u64 = 40_000;
const FEC_LOSS: f64 = 0.01;
const FEC_QUIET_US: u64 = 3_000_000;
const SETTLE_US: u64 = 10_000_000;
const SETTLE_STEP: u64 = 10;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RateConfig {
    pub start_bps: Option<u32>,
    pub fec_allowed: bool,
    pub data_saver: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateEvent {
    Sent { tseq: u32, bytes: usize },
    Feedback(Feedback),
    Rtt { srtt_us: u64 },
    TransportLoss { lost_bytes_total: u64 },
    ViewerReport { decode_backlog_max: u32 },
    Stream { width: u32, height: u32, max_fps: u32 },
    DataSaver(bool),
    Tick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateAction {
    SetBitrate(u32),
    SetFps(u32),
    SetScale(Scale),
    SetFec(bool),
    Settled(u32),
}

#[derive(Debug)]
pub struct RateController {
    history: SendHistory,
    trend: TrendFilter,
    received: Window,
    first_arrival_us: Option<u64>,
    newest_arrival_us: u64,
    outcomes: Window,
    sent: Window,
    transport_lost: Window,
    transport_lost_total: Option<u64>,
    target_bps: f64,
    announced_bps: u32,
    srtt_us: u64,
    data_saver: bool,
    last_update_us: Option<u64>,
    last_decrease_us: Option<u64>,
    settle: Settle,
    fec: FecSwitch,
    ladder: Option<Ladder>,
}

pub fn start_bitrate(remembered: Option<u32>, data_saver: bool) -> u32 {
    remembered
        .unwrap_or(DEFAULT_START_BPS)
        .clamp(MIN_BPS, ceiling_bps(data_saver))
}

impl RateController {
    pub fn new(config: RateConfig) -> Self {
        let start = start_bitrate(config.start_bps, config.data_saver);
        Self {
            history: SendHistory::default(),
            trend: TrendFilter::new(),
            received: Window::new(MEASURE_WINDOW_US),
            first_arrival_us: None,
            newest_arrival_us: 0,
            outcomes: Window::new(MEASURE_WINDOW_US),
            sent: Window::new(MEASURE_WINDOW_US),
            transport_lost: Window::new(MEASURE_WINDOW_US),
            transport_lost_total: None,
            target_bps: f64::from(start),
            announced_bps: start,
            srtt_us: 0,
            data_saver: config.data_saver,
            last_update_us: None,
            last_decrease_us: None,
            settle: Settle {
                since_us: None,
                lowest_bps: start,
                saver_seen: config.data_saver,
                reported_bps: None,
            },
            fec: FecSwitch {
                allowed: config.fec_allowed,
                on: false,
                calm_since_us: None,
            },
            ladder: None,
        }
    }

    pub const fn target_bps(&self) -> u32 {
        self.announced_bps
    }

    pub fn quality(&self) -> Option<Quality> {
        self.ladder.as_ref().map(Ladder::quality)
    }

    fn on_feedback(&mut self, now_us: u64, feedback: &Feedback) {
        for result in self.history.resolve(feedback) {
            self.outcomes.push(now_us, u64::from(result.arrival_us.is_none()));
            if let Some(arrival_us) = result.arrival_us {
                self.trend.add(result.send_us, arrival_us);
                self.received.push(arrival_us, u64::from(result.bytes));
                self.first_arrival_us.get_or_insert(arrival_us);
                self.newest_arrival_us = self.newest_arrival_us.max(arrival_us);
            }
        }
        self.received.expire(self.newest_arrival_us);
        self.adjust(now_us);
    }

    fn on_transport_loss(&mut self, now_us: u64, lost_bytes_total: u64) {
        let previous = self
            .transport_lost_total
            .replace(lost_bytes_total)
            .unwrap_or(lost_bytes_total);
        self.transport_lost
            .push(now_us, lost_bytes_total.saturating_sub(previous));
    }

    fn receive_rate_bps(&self) -> Option<f64> {
        let first_us = self.first_arrival_us?;
        (self.newest_arrival_us >= first_us + MEASURE_WINDOW_US)
            .then(|| float(self.received.sum()) * 8.0 * 1_000_000.0 / float(MEASURE_WINDOW_US))
    }

    fn loss(&self) -> f64 {
        let outcomes = u64::try_from(self.outcomes.len()).unwrap_or(u64::MAX);
        let feedback = loss_ratio(self.outcomes.sum(), outcomes, self.outcomes.len());
        let transport = loss_ratio(self.transport_lost.sum(), self.sent.sum(), self.sent.len());
        feedback.max(transport)
    }

    fn adjust(&mut self, now_us: u64) {
        let elapsed_us = self
            .last_update_us
            .map_or(0, |last_us| now_us.saturating_sub(last_us));
        self.last_update_us = Some(now_us);
        let rate = self.receive_rate_bps();
        let trend = self.trend.trend();
        if self.loss() > LOSS_LIMIT || trend == Trend::Overuse {
            self.decrease(now_us, rate);
        } else if trend == Trend::Flat {
            self.increase(elapsed_us.min(MAX_INCREASE_STEP_US), rate);
        }
    }

    fn increase(&mut self, elapsed_us: u64, rate: Option<f64>) {
        let ceiling = rate.map_or(f64::INFINITY, |rate| rate * RECEIVE_RATE_CEILING);
        if self.target_bps < ceiling {
            let seconds = float(elapsed_us) / 1_000_000.0;
            self.target_bps = (self.target_bps * INCREASE_PER_SECOND.powf(seconds)).min(ceiling);
        }
    }

    fn decrease(&mut self, now_us: u64, rate: Option<f64>) {
        let gap_us = self.srtt_us.max(MIN_DECREASE_GAP_US);
        if self
            .last_decrease_us
            .is_some_and(|last_us| now_us < last_us + gap_us)
        {
            return;
        }
        self.last_decrease_us = Some(now_us);
        self.target_bps = self
            .target_bps
            .min(rate.unwrap_or(self.target_bps) * DECREASE_FACTOR);
    }

    fn expire(&mut self, now_us: u64) {
        self.outcomes.expire(now_us);
        self.sent.expire(now_us);
        self.transport_lost.expire(now_us);
    }

    fn announce_bitrate(&mut self, out: &mut Vec<RateAction>) {
        let ceiling = f64::from(ceiling_bps(self.data_saver));
        self.target_bps = self.target_bps.clamp(f64::from(MIN_BPS), ceiling);
        let bps = whole_bps(self.target_bps);
        if u64::from(bps.abs_diff(self.announced_bps)) * 100 >= u64::from(self.announced_bps) {
            self.announced_bps = bps;
            out.push(RateAction::SetBitrate(bps));
        }
    }

    fn report_settled(&mut self, now_us: u64, out: &mut Vec<RateAction>) {
        let settle = &mut self.settle;
        settle.lowest_bps = settle.lowest_bps.min(self.announced_bps);
        settle.saver_seen |= self.data_saver;
        let since_us = *settle.since_us.get_or_insert(now_us);
        if now_us < since_us + SETTLE_US {
            return;
        }
        let lowest = settle.lowest_bps;
        let moved = settle
            .reported_bps
            .is_none_or(|reported| u64::from(reported.abs_diff(lowest)) * SETTLE_STEP >= u64::from(reported));
        if moved && !settle.saver_seen {
            settle.reported_bps = Some(lowest);
            out.push(RateAction::Settled(lowest));
        }
        settle.since_us = Some(now_us);
        settle.lowest_bps = self.announced_bps;
        settle.saver_seen = self.data_saver;
    }
}

impl StateMachine for RateController {
    type Event = RateEvent;
    type Action = RateAction;

    fn handle(&mut self, now_us: u64, event: RateEvent, out: &mut Vec<RateAction>) {
        self.expire(now_us);
        match event {
            RateEvent::Sent { tseq, bytes } => {
                self.history
                    .record(tseq, now_us, u32::try_from(bytes).unwrap_or(u32::MAX));
                self.sent.push(now_us, u64::try_from(bytes).unwrap_or(u64::MAX));
            }
            RateEvent::Feedback(feedback) => self.on_feedback(now_us, &feedback),
            RateEvent::Rtt { srtt_us } => self.srtt_us = srtt_us,
            RateEvent::TransportLoss { lost_bytes_total } => self.on_transport_loss(now_us, lost_bytes_total),
            RateEvent::ViewerReport { decode_backlog_max } => {
                if let Some(ladder) = self
                    .ladder
                    .as_mut()
                    .filter(|_| decode_backlog_max > BACKLOG_LIMIT)
                {
                    ladder.step_down(out);
                }
            }
            RateEvent::Stream {
                width,
                height,
                max_fps,
            } => {
                self.ladder = Some(Ladder::new(width, height, max_fps, u64::from(self.announced_bps)));
            }
            RateEvent::DataSaver(on) => self.data_saver = on,
            RateEvent::Tick => {}
        }
        self.announce_bitrate(out);
        self.report_settled(now_us, out);
        if let Some(ladder) = &mut self.ladder {
            ladder.evaluate(now_us, u64::from(self.announced_bps), out);
        }
        self.fec.evaluate(now_us, self.srtt_us, self.loss(), out);
    }

    fn next_deadline(&self) -> Option<u64> {
        let ladder = self.ladder.as_ref().and_then(Ladder::deadline);
        ladder
            .into_iter()
            .chain(self.fec.deadline())
            .chain(self.settle.since_us.map(|since_us| since_us + SETTLE_US))
            .min()
    }
}

#[derive(Debug)]
struct Settle {
    since_us: Option<u64>,
    lowest_bps: u32,
    saver_seen: bool,
    reported_bps: Option<u32>,
}

#[derive(Debug)]
struct FecSwitch {
    allowed: bool,
    on: bool,
    calm_since_us: Option<u64>,
}

impl FecSwitch {
    fn evaluate(&mut self, now_us: u64, srtt_us: u64, loss: f64, out: &mut Vec<RateAction>) {
        if !self.allowed {
            return;
        }
        if srtt_us > FEC_SRTT_US || loss > FEC_LOSS {
            self.calm_since_us = None;
            if !self.on {
                self.on = true;
                out.push(RateAction::SetFec(true));
            }
        } else if self.on && srtt_us < FEC_SRTT_US / 2 && loss < FEC_LOSS / 2.0 {
            let since_us = *self.calm_since_us.get_or_insert(now_us);
            if now_us >= since_us + FEC_QUIET_US {
                self.on = false;
                self.calm_since_us = None;
                out.push(RateAction::SetFec(false));
            }
        } else {
            self.calm_since_us = None;
        }
    }

    fn deadline(&self) -> Option<u64> {
        self.calm_since_us.map(|since_us| since_us + FEC_QUIET_US)
    }
}

const fn ceiling_bps(data_saver: bool) -> u32 {
    if data_saver { DATA_SAVER_BPS } else { MAX_BPS }
}

fn loss_ratio(lost: u64, total: u64, samples: usize) -> f64 {
    if samples >= MIN_LOSS_SAMPLES && total > 0 {
        float(lost) / float(total)
    } else {
        0.0
    }
}

#[allow(clippy::cast_precision_loss)]
const fn float(value: u64) -> f64 {
    value as f64
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole_bps(value: f64) -> u32 {
    value.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::feedback::FeedbackBuilder;

    const PACKET: usize = 1_200;
    const BASE_DELAY_US: u64 = 10_000;

    struct Path {
        rate: RateController,
        now: u64,
        tseq: u32,
        credit: f64,
        builder: FeedbackBuilder,
        in_flight: VecDeque<(u64, u32)>,
        queue_free_us: u64,
        actions: Vec<(u64, RateAction)>,
    }

    impl Path {
        fn new(config: RateConfig) -> Self {
            Self {
                rate: RateController::new(config),
                now: 0,
                tseq: 0,
                credit: 0.0,
                builder: FeedbackBuilder::default(),
                in_flight: VecDeque::new(),
                queue_free_us: 0,
                actions: Vec::new(),
            }
        }

        fn handle(&mut self, event: RateEvent) {
            let mut out = Vec::new();
            self.rate.handle(self.now, event, &mut out);
            self.actions
                .extend(out.into_iter().map(|action| (self.now, action)));
        }

        fn run(
            &mut self,
            duration_us: u64,
            send_bps: impl Fn(u32) -> f64,
            capacity_bps: f64,
            lost: impl Fn(u32) -> bool,
        ) {
            let end = self.now + duration_us;
            while self.now < end {
                self.now += 1_000;
                self.credit += send_bps(self.rate.target_bps()) / 8.0 / 1_000.0;
                while self.credit >= float(PACKET as u64) {
                    self.credit -= float(PACKET as u64);
                    let tseq = self.tseq;
                    self.tseq += 1;
                    self.handle(RateEvent::Sent { tseq, bytes: PACKET });
                    let service_us = whole_bps(float(PACKET as u64) * 8.0 * 1_000_000.0 / capacity_bps);
                    self.queue_free_us = self.queue_free_us.max(self.now) + u64::from(service_us);
                    if !lost(tseq) {
                        self.in_flight
                            .push_back((self.queue_free_us + BASE_DELAY_US, tseq));
                    }
                }
                while let Some(&(arrival, tseq)) = self.in_flight.front()
                    && arrival <= self.now
                {
                    self.in_flight.pop_front();
                    self.builder.record(tseq, arrival);
                }
                if self.now.is_multiple_of(20_000) {
                    for feedback in self.builder.drain(0, 0) {
                        self.handle(RateEvent::Feedback(feedback));
                    }
                }
                self.handle(RateEvent::Tick);
            }
        }

        fn bitrates(&self) -> Vec<(u64, u32)> {
            self.actions
                .iter()
                .filter_map(|&(at, action)| match action {
                    RateAction::SetBitrate(bps) => Some((at, bps)),
                    _ => None,
                })
                .collect()
        }

        fn take_actions(&mut self) -> Vec<RateAction> {
            std::mem::take(&mut self.actions)
                .into_iter()
                .map(|(_, action)| action)
                .collect()
        }
    }

    const FAST: f64 = 1e9;

    fn at_target(target: u32) -> f64 {
        f64::from(target)
    }

    fn never(_: u32) -> bool {
        false
    }

    #[test]
    fn the_start_value_is_the_last_stable_bitrate_or_ten_megabits() {
        let start = |start_bps, data_saver| {
            RateController::new(RateConfig {
                start_bps,
                fec_allowed: false,
                data_saver,
            })
            .target_bps()
        };
        let cases = [
            (None, false, 10_000_000),
            (None, true, 5_000_000),
            (Some(3_000_000), false, 3_000_000),
            (Some(80_000_000), false, 80_000_000),
            (Some(8_000_000), true, 5_000_000),
            (Some(1_000), false, MIN_BPS),
            (Some(u32::MAX), false, MAX_BPS),
        ];
        for (remembered, data_saver, expected) in cases {
            assert_eq!(
                start_bitrate(remembered, data_saver),
                expected,
                "{remembered:?} {data_saver}"
            );
            assert_eq!(
                start(remembered, data_saver),
                expected,
                "{remembered:?} {data_saver}"
            );
        }
    }

    fn settled(path: &Path) -> Vec<(u64, u32)> {
        path.actions
            .iter()
            .filter_map(|&(at, action)| match action {
                RateAction::Settled(bps) => Some((at, bps)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_ten_seconds_the_lowest_target_of_that_span_is_reported_as_settled() {
        let mut path = Path::new(RateConfig::default());
        path.run(9_900_000, at_target, FAST, never);
        assert_eq!(settled(&path), []);
        path.run(200_000, at_target, FAST, never);
        assert_eq!(
            settled(&path).iter().map(|&(_, bps)| bps).collect::<Vec<_>>(),
            [DEFAULT_START_BPS]
        );
        path.run(10_000_000, at_target, FAST, never);
        let reports = settled(&path);
        assert_eq!(reports.len(), 2, "{reports:?}");
        let first_of_span = path
            .bitrates()
            .iter()
            .rev()
            .find(|&&(at, _)| at <= reports[0].0)
            .map_or(DEFAULT_START_BPS, |&(_, bps)| bps);
        assert_eq!(reports[1].1, first_of_span);
        assert!(reports[1].1 > DEFAULT_START_BPS * 2);
    }

    #[test]
    fn a_settled_value_is_repeated_only_after_a_ten_percent_move() {
        let mut still = Path::new(RateConfig::default());
        still.run(35_000_000, |_| 4_000_000.0, FAST, never);
        let reports = settled(&still);
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert_eq!(reports[0].1, DEFAULT_START_BPS);
    }

    #[test]
    fn on_a_congested_path_the_settled_value_is_the_trough_below_capacity() {
        let capacity = 8_000_000.0;
        let mut path = Path::new(RateConfig {
            start_bps: Some(20_000_000),
            ..RateConfig::default()
        });
        path.run(40_000_000, at_target, capacity, never);
        let reports = settled(&path);
        assert_ne!(reports, Vec::new());
        for &(_, bps) in &reports {
            assert!(f64::from(bps) < capacity && bps >= MIN_BPS, "{reports:?}");
        }
    }

    #[test]
    fn a_span_with_data_saver_on_is_never_reported() {
        let mut path = Path::new(RateConfig {
            data_saver: true,
            ..RateConfig::default()
        });
        path.run(25_000_000, at_target, FAST, never);
        assert_eq!(settled(&path), []);
        path.handle(RateEvent::DataSaver(false));
        path.run(5_000_000, at_target, FAST, never);
        assert_eq!(settled(&path), []);
        path.run(10_100_000, at_target, FAST, never);
        assert_eq!(settled(&path).len(), 1);
    }

    #[test]
    fn the_settle_span_is_a_deadline_of_its_own() {
        let mut rate = RateController::new(RateConfig::default());
        let mut out = Vec::new();
        assert_eq!(rate.next_deadline(), None);
        rate.handle(1_000, RateEvent::Tick, &mut out);
        assert_eq!(rate.next_deadline(), Some(1_000 + SETTLE_US));
        rate.handle(1_000 + SETTLE_US, RateEvent::Tick, &mut out);
        assert_eq!(out, [RateAction::Settled(DEFAULT_START_BPS)]);
        assert_eq!(rate.next_deadline(), Some(1_000 + 2 * SETTLE_US));
    }

    #[test]
    fn a_flat_delay_grows_the_target_eight_percent_per_second() {
        let mut path = Path::new(RateConfig::default());
        path.run(2_000_000, at_target, FAST, never);
        let target = f64::from(path.rate.target_bps());
        assert!((11_300_000.0..=11_700_000.0).contains(&target), "{target}");
    }

    #[test]
    fn growth_stops_at_one_and_a_half_times_the_receive_rate() {
        let mut path = Path::new(RateConfig {
            start_bps: Some(2_500_000),
            ..RateConfig::default()
        });
        path.run(6_000_000, |_| 2_000_000.0, FAST, never);
        let target = f64::from(path.rate.target_bps());
        assert!((2_850_000.0..=3_150_000.0).contains(&target), "{target}");
    }

    #[test]
    fn a_growing_queue_cuts_the_target_to_0_85_of_the_receive_rate() {
        let mut path = Path::new(RateConfig {
            start_bps: Some(5_000_000),
            ..RateConfig::default()
        });
        path.run(5_000_000, at_target, 6_000_000.0, never);
        let bitrates = path.bitrates();
        let cut = bitrates
            .windows(2)
            .find(|pair| pair[1].1 < pair[0].1)
            .map(|pair| pair[1].1)
            .unwrap();
        assert!((4_800_000..=5_400_000).contains(&cut), "{bitrates:?}");
    }

    #[test]
    fn loss_above_five_percent_cuts_the_target() {
        let mut path = Path::new(RateConfig::default());
        path.run(1_000_000, at_target, FAST, |tseq| tseq % 10 == 0);
        assert!(path.rate.target_bps() < 9_000_000, "{}", path.rate.target_bps());
    }

    #[test]
    fn loss_below_five_percent_does_not_cut_the_target() {
        let mut path = Path::new(RateConfig::default());
        path.run(1_000_000, at_target, FAST, |tseq| tseq % 50 == 0);
        assert!(path.rate.target_bps() > 10_000_000);
    }

    #[test]
    fn cuts_are_at_least_srtt_and_100_ms_apart() {
        for (srtt_us, gap_us) in [(10_000, 100_000), (300_000, 300_000)] {
            let mut path = Path::new(RateConfig::default());
            path.handle(RateEvent::Rtt { srtt_us });
            path.run(2_000_000, at_target, FAST, |tseq| tseq % 4 == 0);
            let bitrates = path.bitrates();
            assert!(bitrates.len() >= 2, "{bitrates:?}");
            for pair in bitrates.windows(2) {
                assert!(pair[1].0 - pair[0].0 >= gap_us, "{srtt_us}: {bitrates:?}");
            }
        }
    }

    #[test]
    fn loss_reported_by_quic_counts_toward_the_loss_rate() {
        let mut path = Path::new(RateConfig::default());
        path.handle(RateEvent::TransportLoss { lost_bytes_total: 0 });
        path.run(200_000, at_target, FAST, never);
        let sent = u64::from(path.tseq) * PACKET as u64;
        path.handle(RateEvent::TransportLoss {
            lost_bytes_total: sent / 5,
        });
        path.run(20_000, at_target, FAST, never);
        assert!(path.rate.target_bps() < 9_000_000, "{}", path.rate.target_bps());
    }

    #[test]
    fn data_saver_caps_the_target_at_five_megabits() {
        let mut path = Path::new(RateConfig::default());
        path.handle(RateEvent::DataSaver(true));
        assert_eq!(path.take_actions(), vec![RateAction::SetBitrate(5_000_000)]);
        path.run(2_000_000, at_target, FAST, never);
        assert_eq!(path.rate.target_bps(), 5_000_000);
        path.handle(RateEvent::DataSaver(false));
        path.run(1_000_000, at_target, FAST, never);
        assert!(path.rate.target_bps() > 5_000_000);
    }

    #[test]
    fn the_bitrate_is_announced_only_after_moving_one_percent() {
        let mut path = Path::new(RateConfig::default());
        path.run(1_000_000, at_target, FAST, never);
        let bitrates = path.bitrates();
        assert_ne!(bitrates, Vec::new());
        let mut previous = 10_000_000_u32;
        for (_, bps) in bitrates {
            assert!(u64::from(bps.abs_diff(previous)) * 100 >= u64::from(previous));
            previous = bps;
        }
    }

    #[test]
    fn the_stream_starts_at_the_ladder_step_the_target_affords() {
        let mut rate = RateController::new(RateConfig {
            start_bps: Some(3_000_000),
            ..RateConfig::default()
        });
        assert_eq!(rate.quality(), None);
        let mut out = Vec::new();
        rate.handle(
            0,
            RateEvent::Stream {
                width: 3840,
                height: 2160,
                max_fps: 60,
            },
            &mut out,
        );
        assert_eq!(
            rate.quality(),
            Some(Quality {
                fps: 30,
                scale: Scale::Full
            })
        );
        assert_eq!(out, vec![]);
    }

    #[test]
    fn a_falling_target_walks_down_the_ladder() {
        let mut path = Path::new(RateConfig::default());
        path.handle(RateEvent::Stream {
            width: 3840,
            height: 2160,
            max_fps: 60,
        });
        path.take_actions();
        path.run(3_000_000, at_target, 2_000_000.0, never);
        let actions = path.take_actions();
        assert!(actions.contains(&RateAction::SetFps(30)), "{actions:?}");
        assert!(
            actions.contains(&RateAction::SetScale(Scale::ThreeQuarters)),
            "{actions:?}"
        );
    }

    #[test]
    fn a_decode_backlog_above_two_lowers_the_frame_rate() {
        let mut path = Path::new(RateConfig::default());
        path.handle(RateEvent::Stream {
            width: 1920,
            height: 1080,
            max_fps: 120,
        });
        path.handle(RateEvent::ViewerReport {
            decode_backlog_max: 2,
        });
        assert_eq!(path.take_actions(), vec![]);
        path.handle(RateEvent::ViewerReport {
            decode_backlog_max: 3,
        });
        assert_eq!(path.take_actions(), vec![RateAction::SetFps(60)]);
    }

    #[test]
    fn fec_turns_on_for_a_long_rtt_and_off_after_three_quiet_seconds() {
        let mut path = Path::new(RateConfig {
            fec_allowed: true,
            ..RateConfig::default()
        });
        path.handle(RateEvent::Rtt { srtt_us: 41_000 });
        assert_eq!(path.take_actions(), vec![RateAction::SetFec(true)]);
        path.now = 1_000_000;
        path.handle(RateEvent::Rtt { srtt_us: 25_000 });
        path.now = 5_000_000;
        path.handle(RateEvent::Tick);
        assert_eq!(path.take_actions(), vec![]);
        path.handle(RateEvent::Rtt { srtt_us: 19_000 });
        assert_eq!(path.rate.next_deadline(), Some(8_000_000));
        path.now = 7_999_999;
        path.handle(RateEvent::Tick);
        assert_eq!(path.take_actions(), vec![]);
        path.now = 8_000_000;
        path.handle(RateEvent::Tick);
        assert_eq!(path.take_actions(), vec![RateAction::SetFec(false)]);
    }

    #[test]
    fn fec_turns_on_for_loss_above_one_percent() {
        let mut path = Path::new(RateConfig {
            fec_allowed: true,
            ..RateConfig::default()
        });
        path.run(300_000, at_target, FAST, |tseq| tseq % 40 == 0);
        assert!(path.take_actions().contains(&RateAction::SetFec(true)));
    }

    #[test]
    fn fec_stays_off_unless_both_sides_support_it() {
        let mut path = Path::new(RateConfig::default());
        path.handle(RateEvent::Rtt { srtt_us: 200_000 });
        assert_eq!(path.take_actions(), vec![]);
    }
}
