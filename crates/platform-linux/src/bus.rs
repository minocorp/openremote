use std::{
    future::Future,
    sync::{OnceLock, mpsc},
    thread,
};

use tokio::runtime::{Builder, Handle};

use crate::error::LinuxError;

#[derive(Debug)]
pub(crate) struct Bus {
    handle: Handle,
}

static SHARED: OnceLock<Option<Bus>> = OnceLock::new();

impl Bus {
    pub(crate) fn shared() -> Result<&'static Self, LinuxError> {
        SHARED
            .get_or_init(Self::spawn)
            .as_ref()
            .ok_or(LinuxError::Unavailable("desktop bus thread"))
    }

    fn spawn() -> Option<Self> {
        let runtime = Builder::new_current_thread().enable_all().build().ok()?;
        let handle = runtime.handle().clone();
        thread::Builder::new()
            .name("openremote-bus".into())
            .spawn(move || runtime.block_on(std::future::pending::<()>()))
            .ok()?;
        Some(Self { handle })
    }

    pub(crate) fn spawn_task(&self, task: impl Future<Output = ()> + Send + 'static) {
        self.handle.spawn(task);
    }

    pub(crate) fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, LinuxError>> + Send + 'static,
    ) -> Result<T, LinuxError> {
        let (reply, answer) = mpsc::channel();
        self.handle.spawn(async move {
            let _ = reply.send(work.await);
        });
        answer
            .recv()
            .map_err(|_| LinuxError::Unavailable("desktop bus thread"))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_runs_on_the_bus_thread_and_its_result_comes_back() {
        let bus = Bus::shared().unwrap();
        let name = bus
            .run(async { Ok(thread::current().name().map(str::to_owned)) })
            .unwrap();
        assert_eq!(name.as_deref(), Some("openremote-bus"));
    }

    #[test]
    fn failures_inside_the_work_are_returned_to_the_caller() {
        let bus = Bus::shared().unwrap();
        let result: Result<(), LinuxError> = bus.run(async { Err(LinuxError::NotAllowed("test")) });
        assert!(matches!(result, Err(LinuxError::NotAllowed("test"))));
    }
}
