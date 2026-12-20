use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use openremote_proto::StateMachine;
use parking_lot::Mutex;

pub struct EventLog<E> {
    ring: Arc<Mutex<Ring<E>>>,
}

struct Ring<E> {
    capacity: usize,
    entries: VecDeque<(u64, E)>,
    overwritten: u64,
}

impl<E> EventLog<E> {
    pub fn with_capacity(capacity: usize) -> Self {
        let ring = Ring {
            capacity,
            entries: VecDeque::with_capacity(capacity),
            overwritten: 0,
        };
        Self {
            ring: Arc::new(Mutex::new(ring)),
        }
    }

    pub fn record(&self, now_us: u64, event: E) {
        let mut ring = self.ring.lock();
        if ring.capacity == 0 {
            ring.overwritten += 1;
            return;
        }
        if ring.entries.len() == ring.capacity {
            ring.entries.pop_front();
            ring.overwritten += 1;
        }
        ring.entries.push_back((now_us, event));
    }

    pub fn len(&self) -> usize {
        self.ring.lock().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ring.lock().entries.is_empty()
    }

    pub fn overwritten(&self) -> u64 {
        self.ring.lock().overwritten
    }
}

impl<E: Clone> EventLog<E> {
    pub fn entries(&self) -> Vec<(u64, E)> {
        self.ring.lock().entries.iter().cloned().collect()
    }
}

impl<E> Clone for EventLog<E> {
    fn clone(&self) -> Self {
        Self {
            ring: Arc::clone(&self.ring),
        }
    }
}

impl<E> fmt::Debug for EventLog<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ring = self.ring.lock();
        f.debug_struct("EventLog")
            .field("capacity", &ring.capacity)
            .field("len", &ring.entries.len())
            .field("overwritten", &ring.overwritten)
            .finish()
    }
}

pub struct Recorder<M: StateMachine> {
    machine: M,
    log: EventLog<M::Event>,
}

impl<M: StateMachine> Recorder<M> {
    pub fn new(machine: M, log: EventLog<M::Event>) -> Self {
        Self { machine, log }
    }

    pub fn machine(&self) -> &M {
        &self.machine
    }

    pub fn into_machine(self) -> M {
        self.machine
    }
}

impl<M: StateMachine> StateMachine for Recorder<M>
where
    M::Event: Clone,
{
    type Event = M::Event;
    type Action = M::Action;

    fn handle(&mut self, now_us: u64, event: Self::Event, out: &mut Vec<Self::Action>) {
        self.log.record(now_us, event.clone());
        self.machine.handle(now_us, event, out);
    }

    fn next_deadline(&self) -> Option<u64> {
        self.machine.next_deadline()
    }
}

impl<M: StateMachine> fmt::Debug for Recorder<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recorder")
            .field("log", &self.log)
            .finish_non_exhaustive()
    }
}

pub fn replay<M: StateMachine>(
    machine: &mut M,
    events: impl IntoIterator<Item = (u64, M::Event)>,
) -> Vec<(u64, M::Action)> {
    let mut actions = Vec::new();
    let mut out = Vec::new();
    for (now_us, event) in events {
        machine.handle(now_us, event, &mut out);
        actions.extend(out.drain(..).map(|action| (now_us, action)));
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::harness::Harness;
    use crate::harness::alarms::{Action, Alarms, Event};

    #[test]
    fn the_log_keeps_the_newest_events_and_counts_the_overwritten_ones() {
        let log = EventLog::with_capacity(2);
        for (now_us, event) in [(1, 'a'), (2, 'b'), (3, 'c')] {
            log.record(now_us, event);
        }
        assert_eq!(log.entries(), vec![(2, 'b'), (3, 'c')]);
        assert_eq!(log.overwritten(), 1);
    }

    #[test]
    fn a_log_without_room_only_counts() {
        let log = EventLog::with_capacity(0);
        log.record(1, 'a');
        assert!(log.is_empty());
        assert_eq!(log.overwritten(), 1);
    }

    #[test]
    fn the_recorder_logs_every_event_with_its_time_including_timer_events() {
        let log = EventLog::with_capacity(16);
        let recorder = Recorder::new(Alarms::default(), log.clone());
        let mut harness = Harness::new(recorder, FakeClock::default(), |_| Event::Timer);
        harness.run([(5, Event::Arm(8)), (20, Event::Ping)]);
        assert_eq!(
            log.entries(),
            vec![(5, Event::Arm(8)), (8, Event::Timer), (20, Event::Ping)]
        );
    }

    #[test]
    fn replaying_a_recorded_log_reproduces_the_original_actions() {
        let log = EventLog::with_capacity(64);
        let recorder = Recorder::new(Alarms::default(), log.clone());
        let mut harness = Harness::new(recorder, FakeClock::default(), |_| Event::Timer);
        let original = harness.run([(0, Event::Arm(30)), (10, Event::Arm(15)), (40, Event::Ping)]);
        let replayed = replay(&mut Alarms::default(), log.entries());
        assert_eq!(replayed, original);
        assert_eq!(replayed.last(), Some(&(40, Action::Pong(40))));
    }
}
