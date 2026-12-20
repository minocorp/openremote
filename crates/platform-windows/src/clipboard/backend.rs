use std::{
    fmt,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::Duration,
};

use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};
use windows::Win32::Foundation::HWND;

use super::owner::{Job, Owner, RUN_JOBS};
use crate::{
    error::WindowsError,
    win::window::{WindowStyle, WindowThread},
};

const REPLY_TIMEOUT: Duration = Duration::from_secs(15);

pub struct WindowsClipboardBackend {
    jobs: Sender<Job>,
    window: WindowThread,
}

impl WindowsClipboardBackend {
    pub fn new() -> Result<Self, WindowsError> {
        let (jobs, inbox) = mpsc::channel();
        let window = WindowThread::spawn("openremote-clipboard", WindowStyle::HIDDEN, move || {
            Ok(Owner::new(inbox))
        })?;
        Ok(Self { jobs, window })
    }

    fn call<T, F>(&self, job: F) -> Result<T, CallError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Owner, HWND) -> T + Send + 'static,
    {
        let (reply, answer) = mpsc::channel();
        let boxed: Job = Box::new(move |owner, window| {
            reply.send(job(owner, window)).ok();
        });
        self.jobs.send(boxed).map_err(|_| CallError::Disconnected)?;
        self.window.post(RUN_JOBS, 0, 0);
        answer.recv_timeout(REPLY_TIMEOUT).map_err(|error| match error {
            RecvTimeoutError::Timeout => CallError::TimedOut,
            RecvTimeoutError::Disconnected => CallError::Disconnected,
        })
    }
}

impl fmt::Debug for WindowsClipboardBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowsClipboardBackend")
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

impl ClipboardBackend for WindowsClipboardBackend {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        self.call(move |owner, _| owner.watch(sink))
    }

    fn unwatch(&mut self) {
        self.call(|owner, _| owner.unwatch()).ok();
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.call(move |owner, window| owner.read(window, format))?
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        let formats = formats.to_vec();
        self.call(move |owner, window| owner.promise(window, formats, provider))?
            .map_err(CallError::from)
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let items = items.to_vec();
        self.call(move |owner, window| owner.write(window, &items))?
            .map_err(CallError::from)
    }
}
