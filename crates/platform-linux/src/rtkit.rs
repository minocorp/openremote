use rustix::thread::gettid;

use crate::{bus::Bus, error::LinuxError};

const MEDIA_NICE_LEVEL: i32 = -11;

#[zbus::proxy(
    interface = "org.freedesktop.RealtimeKit1",
    default_service = "org.freedesktop.RealtimeKit1",
    default_path = "/org/freedesktop/RealtimeKit1"
)]
trait RealtimeKit {
    fn make_thread_high_priority(&self, thread: u64, priority: i32) -> zbus::Result<()>;
}

pub(crate) fn raise_current_thread() {
    let thread = u64::from(gettid().as_raw_nonzero().get().unsigned_abs());
    match Bus::shared() {
        Ok(bus) => bus.spawn_task(async move {
            if let Err(error) = raise(thread).await {
                tracing::debug!(%error, thread, "rtkit did not raise the media thread");
            }
        }),
        Err(error) => tracing::debug!(%error, "no bus for rtkit"),
    }
}

async fn raise(thread: u64) -> Result<(), LinuxError> {
    let connection = zbus::Connection::system()
        .await
        .map_err(|error| LinuxError::failed("system bus", error))?;
    RealtimeKitProxy::new(&connection)
        .await
        .map_err(|error| LinuxError::failed("rtkit", error))?
        .make_thread_high_priority(thread, MEDIA_NICE_LEVEL)
        .await
        .map_err(|error| LinuxError::failed("rtkit", error))
}
