use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use openremote_media::Clock;
use tokio::runtime::Handle;
use tokio::time::Instant;

#[derive(Debug, Clone, Default)]
pub struct FakeClock {
    now_us: Arc<AtomicU64>,
}

impl FakeClock {
    pub fn starting_at(now_us: u64) -> Self {
        Self {
            now_us: Arc::new(AtomicU64::new(now_us)),
        }
    }

    pub fn now_us(&self) -> u64 {
        self.now_us.load(Ordering::SeqCst)
    }

    pub fn advance(&self, by: Duration) -> u64 {
        let step = u64::try_from(by.as_micros()).unwrap_or(u64::MAX);
        let (Ok(before) | Err(before)) = self.now_us.try_update(Ordering::SeqCst, Ordering::SeqCst, |now| {
            Some(now.saturating_add(step))
        });
        before.saturating_add(step)
    }

    pub fn advance_to(&self, at_us: u64) -> u64 {
        self.now_us.fetch_max(at_us, Ordering::SeqCst).max(at_us)
    }
}

pub fn tokio_clock(starting_at_us: u64) -> Clock {
    let runtime = Handle::try_current().ok();
    let origin = Instant::now();
    Clock::new(move || {
        let _inside = runtime.as_ref().map(Handle::enter);
        let elapsed_us = u64::try_from(origin.elapsed().as_micros()).unwrap_or(u64::MAX);
        starting_at_us.saturating_add(elapsed_us)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paused_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
    }

    #[test]
    fn every_clone_sees_the_clock_advance() {
        let clock = FakeClock::starting_at(1_000);
        let shared = clock.clone();
        assert_eq!(clock.advance(Duration::from_millis(5)), 6_000);
        assert_eq!(shared.now_us(), 6_000);
    }

    #[test]
    fn the_clock_never_moves_backwards() {
        let clock = FakeClock::starting_at(10_000);
        assert_eq!(clock.advance_to(4_000), 10_000);
        assert_eq!(clock.advance_to(12_000), 12_000);
        assert_eq!(clock.now_us(), 12_000);
    }

    #[test]
    fn advancing_saturates_instead_of_wrapping() {
        let clock = FakeClock::starting_at(u64::MAX - 1);
        assert_eq!(clock.advance(Duration::from_secs(1)), u64::MAX);
    }

    #[test]
    fn a_tokio_clock_starts_where_it_is_told_and_follows_paused_virtual_time() {
        paused_runtime().block_on(async {
            let clock = tokio_clock(5_000_000_000);
            assert_eq!(clock.now_us(), 5_000_000_000);
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            assert_eq!(clock.now_us(), 5_001_500_000);
        });
    }

    #[test]
    fn a_tokio_clock_reads_virtual_time_even_from_a_thread_outside_the_runtime() {
        paused_runtime().block_on(async {
            let clock = tokio_clock(0);
            tokio::time::sleep(Duration::from_secs(2)).await;
            let reader = clock.clone();
            let read = std::thread::spawn(move || reader.now_us()).join().unwrap();
            assert_eq!(read, 2_000_000);
        });
    }

    #[test]
    fn outside_a_runtime_a_tokio_clock_follows_real_time_without_going_back() {
        let clock = tokio_clock(3_000_000);
        let first = clock.now_us();
        let second = clock.now_us();
        assert!(3_000_000 <= first && first <= second);
    }
}
