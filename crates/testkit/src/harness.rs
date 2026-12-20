use std::fmt;
use std::time::Duration;

use openremote_proto::StateMachine;

use crate::clock::FakeClock;

const TIMER_STORM: usize = 10_000;

pub struct Harness<M: StateMachine> {
    machine: M,
    clock: FakeClock,
    timer: Box<dyn FnMut(u64) -> M::Event>,
}

impl<M: StateMachine> Harness<M> {
    pub fn new(machine: M, clock: FakeClock, timer: impl FnMut(u64) -> M::Event + 'static) -> Self {
        Self {
            machine,
            clock,
            timer: Box::new(timer),
        }
    }

    pub fn clock(&self) -> &FakeClock {
        &self.clock
    }

    pub fn machine(&self) -> &M {
        &self.machine
    }

    pub fn machine_mut(&mut self) -> &mut M {
        &mut self.machine
    }

    pub fn into_machine(self) -> M {
        self.machine
    }

    pub fn feed(&mut self, event: M::Event) -> Vec<M::Action> {
        let mut out = Vec::new();
        self.machine.handle(self.clock.now_us(), event, &mut out);
        out
    }

    pub fn advance(&mut self, by: Duration) -> Vec<(u64, M::Action)> {
        let step = u64::try_from(by.as_micros()).unwrap_or(u64::MAX);
        self.advance_to(self.clock.now_us().saturating_add(step))
    }

    pub fn advance_to(&mut self, target_us: u64) -> Vec<(u64, M::Action)> {
        let mut fired = Vec::new();
        let mut repeats = 0;
        let mut previous = None;
        while let Some(deadline) = self
            .machine
            .next_deadline()
            .filter(|&deadline| deadline <= target_us)
        {
            repeats = if previous == Some(deadline) {
                repeats + 1
            } else {
                0
            };
            assert!(
                repeats < TIMER_STORM,
                "the machine keeps its deadline at {deadline} µs after {TIMER_STORM} timer events"
            );
            previous = Some(deadline);
            let now_us = self.clock.advance_to(deadline);
            let event = (self.timer)(deadline);
            fired.extend(self.feed(event).into_iter().map(|action| (now_us, action)));
        }
        self.clock.advance_to(target_us);
        fired
    }

    pub fn run(&mut self, script: impl IntoIterator<Item = (u64, M::Event)>) -> Vec<(u64, M::Action)> {
        let mut actions = Vec::new();
        for (at_us, event) in script {
            actions.extend(self.advance_to(at_us));
            let now_us = self.clock.now_us();
            actions.extend(self.feed(event).into_iter().map(|action| (now_us, action)));
        }
        actions
    }
}

impl<M: StateMachine> fmt::Debug for Harness<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Harness")
            .field("now_us", &self.clock.now_us())
            .field("next_deadline", &self.machine.next_deadline())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
pub(crate) mod alarms {
    use std::collections::BTreeSet;

    use openremote_proto::StateMachine;

    #[derive(Debug, Default)]
    pub(crate) struct Alarms {
        pending: BTreeSet<u64>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) enum Event {
        Arm(u64),
        Ping,
        Timer,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) enum Action {
        Armed(u64),
        Pong(u64),
        Rang(u64),
    }

    impl StateMachine for Alarms {
        type Event = Event;
        type Action = Action;

        fn handle(&mut self, now_us: u64, event: Event, out: &mut Vec<Action>) {
            match event {
                Event::Arm(at_us) => {
                    self.pending.insert(at_us);
                    out.push(Action::Armed(at_us));
                }
                Event::Ping => out.push(Action::Pong(now_us)),
                Event::Timer => {
                    while let Some(at_us) = self.pending.pop_first() {
                        if at_us > now_us {
                            self.pending.insert(at_us);
                            break;
                        }
                        out.push(Action::Rang(at_us));
                    }
                }
            }
        }

        fn next_deadline(&self) -> Option<u64> {
            self.pending.first().copied()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::alarms::{Action, Alarms, Event};
    use super::*;

    fn harness(clock: &FakeClock) -> Harness<Alarms> {
        Harness::new(Alarms::default(), clock.clone(), |_| Event::Timer)
    }

    #[test]
    fn feeding_an_event_hands_the_machine_the_current_time() {
        let clock = FakeClock::starting_at(42);
        assert_eq!(harness(&clock).feed(Event::Ping), vec![Action::Pong(42)]);
    }

    #[test]
    fn a_script_interleaves_fired_deadlines_with_scripted_events_in_time_order() {
        let clock = FakeClock::default();
        let mut alarms = harness(&clock);
        let actions = alarms.run([(0, Event::Arm(30)), (0, Event::Arm(10)), (50, Event::Arm(70))]);
        assert_eq!(
            actions,
            vec![
                (0, Action::Armed(30)),
                (0, Action::Armed(10)),
                (10, Action::Rang(10)),
                (30, Action::Rang(30)),
                (50, Action::Armed(70)),
            ]
        );
        assert_eq!(alarms.machine().next_deadline(), Some(70));
    }

    #[test]
    fn deadlines_beyond_the_target_stay_pending_until_time_reaches_them() {
        let clock = FakeClock::default();
        let mut alarms = harness(&clock);
        alarms.feed(Event::Arm(2_000));
        assert_eq!(
            alarms.advance(Duration::from_millis(1)),
            Vec::<(u64, Action)>::new()
        );
        assert_eq!(clock.now_us(), 1_000);
        assert_eq!(
            alarms.advance(Duration::from_millis(1)),
            vec![(2_000, Action::Rang(2_000))]
        );
    }

    #[test]
    fn a_deadline_already_passed_on_the_shared_clock_fires_at_the_current_time() {
        let clock = FakeClock::default();
        let mut alarms = harness(&clock);
        alarms.feed(Event::Arm(10));
        clock.advance_to(100);
        assert_eq!(alarms.advance_to(100), vec![(100, Action::Rang(10))]);
    }

    #[test]
    #[should_panic(expected = "keeps its deadline")]
    fn a_machine_that_never_clears_its_deadline_fails_the_test() {
        #[derive(Debug)]
        struct Stuck;
        impl StateMachine for Stuck {
            type Event = ();
            type Action = ();
            fn handle(&mut self, _now_us: u64, (): (), _out: &mut Vec<()>) {}
            fn next_deadline(&self) -> Option<u64> {
                Some(5)
            }
        }
        Harness::new(Stuck, FakeClock::default(), |_| ()).advance_to(10);
    }
}
