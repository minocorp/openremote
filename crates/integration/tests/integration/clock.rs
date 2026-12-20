use std::future::Future;
use std::time::Duration;

use tokio::time::Instant;

const YIELDS_PER_STEP: usize = 8;
const STEP: Duration = Duration::from_millis(1);

pub(crate) fn on_virtual_clock<F: Future>(test: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(test)
}

pub(crate) async fn let_threads_run() {
    for _ in 0..YIELDS_PER_STEP {
        tokio::task::yield_now().await;
        std::thread::yield_now();
    }
}

pub(crate) async fn step() {
    tokio::time::sleep(STEP).await;
    let_threads_run().await;
}

pub(crate) async fn eventually(within: Duration, what: &str, mut done: impl FnMut() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() <= within,
            "{what} did not happen within {within:?}"
        );
        step().await;
    }
    start.elapsed()
}

pub(crate) async fn pass(duration: Duration) {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        step().await;
    }
}
