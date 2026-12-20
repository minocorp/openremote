use openremote_proto::StateMachine;

const MICROS_PER_SECOND: u64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PacerEvent {
    Damaged,
    FpsChanged(u32),
    Tick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PacerAction {
    PollPointer,
    Capture,
}

#[derive(Debug)]
pub(super) struct Pacer {
    interval_us: u64,
    next_tick_us: u64,
    damaged: bool,
}

impl Pacer {
    pub(super) fn new(fps: u32) -> Self {
        Self {
            interval_us: interval_us(fps),
            next_tick_us: 0,
            damaged: true,
        }
    }
}

fn interval_us(fps: u32) -> u64 {
    MICROS_PER_SECOND / u64::from(fps.max(1))
}

impl StateMachine for Pacer {
    type Event = PacerEvent;
    type Action = PacerAction;

    fn handle(&mut self, now_us: u64, event: PacerEvent, out: &mut Vec<PacerAction>) {
        match event {
            PacerEvent::Damaged => self.damaged = true,
            PacerEvent::FpsChanged(fps) => {
                self.interval_us = interval_us(fps);
                self.next_tick_us = self.next_tick_us.min(now_us + self.interval_us);
            }
            PacerEvent::Tick => {
                if now_us < self.next_tick_us {
                    return;
                }
                let on_time = now_us - self.next_tick_us < self.interval_us;
                self.next_tick_us = if on_time {
                    self.next_tick_us + self.interval_us
                } else {
                    now_us + self.interval_us
                };
                out.push(PacerAction::PollPointer);
                if std::mem::take(&mut self.damaged) {
                    out.push(PacerAction::Capture);
                }
            }
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        Some(self.next_tick_us)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(pacer: &mut Pacer, now_us: u64) -> Vec<PacerAction> {
        let mut out = Vec::new();
        pacer.handle(now_us, PacerEvent::Tick, &mut out);
        out
    }

    #[test]
    fn the_first_tick_captures_without_any_damage() {
        let mut pacer = Pacer::new(50);
        assert_eq!(pacer.next_deadline(), Some(0));
        assert_eq!(
            tick(&mut pacer, 5),
            [PacerAction::PollPointer, PacerAction::Capture]
        );
    }

    #[test]
    fn an_undamaged_screen_is_not_captured_again() {
        let mut pacer = Pacer::new(50);
        tick(&mut pacer, 0);
        assert_eq!(tick(&mut pacer, 20_000), [PacerAction::PollPointer]);
        assert_eq!(tick(&mut pacer, 40_000), [PacerAction::PollPointer]);
    }

    #[test]
    fn damage_is_captured_at_the_next_tick_and_only_once() {
        let mut pacer = Pacer::new(50);
        tick(&mut pacer, 0);
        let mut out = Vec::new();
        pacer.handle(1_000, PacerEvent::Damaged, &mut out);
        pacer.handle(2_000, PacerEvent::Damaged, &mut out);
        assert_eq!(out, Vec::<PacerAction>::new());
        assert_eq!(
            tick(&mut pacer, 20_000),
            [PacerAction::PollPointer, PacerAction::Capture]
        );
        assert_eq!(tick(&mut pacer, 40_000), [PacerAction::PollPointer]);
    }

    #[test]
    fn ticks_stay_on_the_frame_grid_and_ignore_early_wakeups() {
        let mut pacer = Pacer::new(100);
        tick(&mut pacer, 0);
        assert_eq!(pacer.next_deadline(), Some(10_000));
        assert_eq!(tick(&mut pacer, 9_000), Vec::<PacerAction>::new());
        tick(&mut pacer, 10_500);
        assert_eq!(pacer.next_deadline(), Some(20_000));
    }

    #[test]
    fn a_late_tick_restarts_the_grid_from_now() {
        let mut pacer = Pacer::new(100);
        tick(&mut pacer, 0);
        tick(&mut pacer, 500_000);
        assert_eq!(pacer.next_deadline(), Some(510_000));
    }

    #[test]
    fn a_faster_rate_pulls_the_next_tick_closer() {
        let mut pacer = Pacer::new(1);
        tick(&mut pacer, 0);
        assert_eq!(pacer.next_deadline(), Some(1_000_000));
        let mut out = Vec::new();
        pacer.handle(100_000, PacerEvent::FpsChanged(60), &mut out);
        assert_eq!(pacer.next_deadline(), Some(100_000 + 16_666));
        pacer.handle(200_000, PacerEvent::FpsChanged(0), &mut out);
        assert_eq!(pacer.next_deadline(), Some(100_000 + 16_666));
    }
}
