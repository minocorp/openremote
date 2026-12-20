use std::fmt;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[derive(Clone)]
pub struct Clock {
    now_us: Arc<dyn Fn() -> u64 + Send + Sync>,
    lockstep: Option<Arc<Lockstep>>,
}

#[derive(Debug, Default)]
struct Lockstep {
    handed_back: Mutex<u64>,
    changed: Condvar,
}

#[must_use]
#[derive(Debug)]
pub struct HandBack(Option<(Arc<Lockstep>, u64)>);

#[must_use]
#[derive(Debug)]
pub struct Handoff(Option<Receiver<()>>);

#[derive(Debug)]
pub struct HandoffDone(Option<Sender<()>>);

impl Clock {
    pub fn new(now_us: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        Self {
            now_us: Arc::new(now_us),
            lockstep: None,
        }
    }

    #[must_use]
    pub fn in_lockstep(self) -> Self {
        Self {
            lockstep: Some(Arc::default()),
            ..self
        }
    }

    pub fn hand_off(&self) -> (Handoff, HandoffDone) {
        if self.lockstep.is_some() {
            let (done, finished) = mpsc::channel();
            (Handoff(Some(finished)), HandoffDone(Some(done)))
        } else {
            (Handoff(None), HandoffDone(None))
        }
    }

    pub fn hand_back(&self) {
        if let Some(lockstep) = &self.lockstep {
            *lockstep.handed_back() += 1;
            lockstep.changed.notify_all();
        }
    }

    pub fn next_hand_back(&self) -> HandBack {
        HandBack(
            self.lockstep
                .as_ref()
                .map(|lockstep| (Arc::clone(lockstep), *lockstep.handed_back())),
        )
    }

    pub fn now_us(&self) -> u64 {
        (self.now_us)()
    }

    pub fn until(&self, deadline_us: u64) -> Duration {
        Duration::from_micros(deadline_us.saturating_sub(self.now_us()))
    }
}

impl Handoff {
    pub fn wait(self) {
        if let Some(finished) = self.0 {
            let _ = finished.recv();
        }
    }
}

impl HandoffDone {
    pub fn finish(self) {
        drop(self.0);
    }
}

impl Lockstep {
    fn handed_back(&self) -> MutexGuard<'_, u64> {
        self.handed_back.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HandBack {
    #[must_use]
    pub fn arrived(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|(lockstep, seen)| *lockstep.handed_back() > *seen)
    }

    pub fn wait(self) {
        if let Some((lockstep, seen)) = self.0 {
            let mut handed_back = lockstep.handed_back();
            while *handed_back <= seen {
                handed_back = lockstep
                    .changed
                    .wait(handed_back)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}

impl fmt::Debug for Clock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Clock")
            .field("now_us", &self.now_us())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::thread;

    use super::*;

    fn shared_source(start_us: u64) -> (Arc<AtomicU64>, Clock) {
        let source = Arc::new(AtomicU64::new(start_us));
        let read = Arc::clone(&source);
        (source, Clock::new(move || read.load(Ordering::SeqCst)))
    }

    #[test]
    fn the_clock_reads_the_source_the_platform_gave_it() {
        let (source, clock) = shared_source(7_000_000_000);
        assert_eq!(clock.now_us(), 7_000_000_000);
        source.store(7_000_016_667, Ordering::SeqCst);
        assert_eq!(clock.now_us(), 7_000_016_667);
    }

    #[test]
    fn every_clone_reads_the_same_source() {
        let (source, clock) = shared_source(1_000);
        let copy = clock.clone();
        source.store(2_500, Ordering::SeqCst);
        assert_eq!((clock.now_us(), copy.now_us()), (2_500, 2_500));
    }

    #[test]
    fn the_wait_until_a_deadline_is_the_time_left_and_never_negative() {
        let cases = [
            (1_000, 4_500, Duration::from_micros(3_500)),
            (5_000, 5_000, Duration::ZERO),
            (9_000, 2_000, Duration::ZERO),
            (0, u64::MAX, Duration::from_micros(u64::MAX)),
        ];
        for (now_us, deadline_us, expected) in cases {
            let clock = Clock::new(move || now_us);
            assert_eq!(
                clock.until(deadline_us),
                expected,
                "now {now_us} deadline {deadline_us}"
            );
        }
    }

    #[test]
    fn a_handoff_on_a_free_running_clock_never_waits_for_the_work() {
        let (handoff, done) = Clock::new(|| 0).hand_off();
        handoff.wait();
        done.finish();
    }

    #[test]
    fn a_handoff_in_lockstep_waits_until_the_media_thread_finished_the_work() {
        let (handoff, done) = Clock::new(|| 0).in_lockstep().hand_off();
        let worked = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&worked);
        let media = thread::spawn(move || {
            flag.store(true, Ordering::SeqCst);
            done.finish();
        });
        handoff.wait();
        assert!(worked.load(Ordering::SeqCst));
        media.join().unwrap();
    }

    #[test]
    fn work_dropped_before_it_ran_still_releases_the_sender() {
        let (handoff, done) = Clock::new(|| 0).in_lockstep().hand_off();
        drop(done);
        handoff.wait();
    }

    #[test]
    fn a_clock_in_lockstep_still_reads_its_source() {
        let (source, clock) = shared_source(3_000);
        let clock = clock.in_lockstep();
        source.store(4_000, Ordering::SeqCst);
        assert_eq!(clock.now_us(), 4_000);
    }

    #[test]
    fn a_hand_back_on_a_free_running_clock_has_always_arrived() {
        let clock = Clock::new(|| 0);
        let hand_back = clock.next_hand_back();
        assert!(hand_back.arrived());
        hand_back.wait();
    }

    #[test]
    fn a_hand_back_made_before_the_wait_began_does_not_count() {
        let clock = Clock::new(|| 0).in_lockstep();
        clock.hand_back();
        assert!(!clock.next_hand_back().arrived());
    }

    #[test]
    fn waiting_for_a_hand_back_ends_when_a_thread_hands_back_through_a_clone() {
        let clock = Clock::new(|| 0).in_lockstep();
        let hand_back = clock.next_hand_back();
        let watched = clock.next_hand_back();
        let thread_clock = clock.clone();
        let paste = thread::spawn(move || thread_clock.hand_back());
        hand_back.wait();
        assert!(watched.arrived());
        paste.join().unwrap();
    }

    #[test]
    fn the_debug_form_shows_the_current_reading() {
        let clock = Clock::new(|| 42);
        assert_eq!(format!("{clock:?}"), "Clock { now_us: 42 }");
    }
}
