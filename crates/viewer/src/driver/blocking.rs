use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use openremote_media::Clock;
use tokio::sync::oneshot;

pub(super) struct Blocking<T>(oneshot::Receiver<T>);

pub(super) fn spawn<T: Send + 'static>(
    clock: &Clock,
    work: impl FnOnce() -> T + Send + 'static,
) -> Blocking<T> {
    let (handoff, done) = clock.hand_off();
    let (result, answer) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let _ = result.send(work());
        done.finish();
    });
    handoff.wait();
    Blocking(answer)
}

impl<T> Future for Blocking<T> {
    type Output = Option<T>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<T>> {
        Pin::new(&mut self.0).poll(context).map(Result::ok)
    }
}
