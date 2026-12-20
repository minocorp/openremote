use std::fmt;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub struct Clock {
    now_us: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl Clock {
    pub fn new(now_us: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        Self {
            now_us: Arc::new(now_us),
        }
    }

    pub fn now_us(&self) -> u64 {
        (self.now_us)()
    }

    pub fn until(&self, deadline_us: u64) -> Duration {
        Duration::from_micros(deadline_us.saturating_sub(self.now_us()))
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
    use std::sync::atomic::{AtomicU64, Ordering};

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
    fn the_debug_form_shows_the_current_reading() {
        let clock = Clock::new(|| 42);
        assert_eq!(format!("{clock:?}"), "Clock { now_us: 42 }");
    }
}
