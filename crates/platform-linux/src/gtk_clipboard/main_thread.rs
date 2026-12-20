use std::future::Future;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use gtk4::glib::{self, MainContext};
use openremote_media::CallError;

pub(super) const CLIPBOARD_WAIT: Duration = Duration::from_secs(10);

pub(super) fn on_main_thread<T, F>(job: impl FnOnce() -> F + Send + 'static) -> Result<T, CallError>
where
    T: Send + 'static,
    F: Future<Output = Result<T, CallError>> + 'static,
{
    if MainContext::default().is_owner() {
        return Err(CallError::Failed(
            "the GTK thread cannot wait for its own clipboard".to_owned(),
        ));
    }
    let (reply, answer) = mpsc::sync_channel(1);
    post(move || {
        MainContext::default().spawn_local(async move {
            let _ = reply.send(job().await);
        });
    });
    answer.recv_timeout(CLIPBOARD_WAIT).map_err(gave_up)?
}

pub(super) fn post(job: impl FnOnce() + Send + 'static) {
    glib::idle_add_once(job);
}

fn gave_up(error: RecvTimeoutError) -> CallError {
    match error {
        RecvTimeoutError::Timeout => CallError::TimedOut,
        RecvTimeoutError::Disconnected => CallError::Disconnected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_main_loop_that_does_not_answer_is_a_timeout_or_a_disconnect() {
        assert_eq!(gave_up(RecvTimeoutError::Timeout), CallError::TimedOut);
        assert_eq!(gave_up(RecvTimeoutError::Disconnected), CallError::Disconnected);
    }
}
