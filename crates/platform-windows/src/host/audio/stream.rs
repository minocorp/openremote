use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread::JoinHandle,
};

use windows::Win32::{
    Foundation::HANDLE,
    System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects},
};

use super::{apartment::Apartment, endpoints::Endpoints};
use crate::{
    error::{OsContext, WindowsError},
    win::{
        handle::OwnedHandle,
        thread::{MediaTask, spawn_media},
    },
};

const WAIT_MS: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    Stop,
    DefaultChanged,
}

pub(crate) trait Stream {
    fn ready(&self) -> HANDLE;
    fn service(&mut self);
    fn reopen(&mut self);
}

#[derive(Debug, Clone)]
pub(crate) struct Waker {
    signals: Sender<Signal>,
    event: Arc<OwnedHandle>,
}

impl Waker {
    fn new() -> Result<(Self, Receiver<Signal>), WindowsError> {
        let (signals, inbox) = mpsc::channel();
        let event = Arc::new(auto_reset_event()?);
        Ok((Self { signals, event }, inbox))
    }

    pub(crate) fn send(&self, signal: Signal) {
        self.signals.send(signal).ok();
        unsafe { SetEvent(self.event.get()) }.ok();
    }
}

#[derive(Debug)]
pub(crate) struct Running {
    waker: Waker,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    pub(crate) fn spawn<S, F>(name: &str, open: F) -> Result<Self, WindowsError>
    where
        S: Stream,
        F: FnOnce(Endpoints) -> Result<S, WindowsError> + Send + 'static,
    {
        let (waker, inbox) = Waker::new()?;
        let (ready, started) = mpsc::channel();
        let shared = waker.clone();
        let thread = spawn_media(name, MediaTask::Audio, move || {
            serve(shared, &inbox, &ready, open);
        })?;
        let running = Self {
            waker,
            thread: Some(thread),
        };
        started
            .recv()
            .unwrap_or(Err(WindowsError::Unavailable("an audio thread")))
            .map(|()| running)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.waker.send(Signal::Stop);
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

pub(crate) fn auto_reset_event() -> Result<OwnedHandle, WindowsError> {
    unsafe { CreateEventW(None, false, false, None) }
        .os("CreateEventW")
        .map(OwnedHandle::new)
}

fn serve<S, F>(waker: Waker, inbox: &Receiver<Signal>, ready: &Sender<Result<(), WindowsError>>, open: F)
where
    S: Stream,
    F: FnOnce(Endpoints) -> Result<S, WindowsError>,
{
    let _apartment = match Apartment::enter() {
        Ok(apartment) => apartment,
        Err(error) => {
            ready.send(Err(error)).ok();
            return;
        }
    };
    let wake = waker.event.get();
    let mut stream = match Endpoints::watch(waker).and_then(open) {
        Ok(stream) => stream,
        Err(error) => {
            ready.send(Err(error)).ok();
            return;
        }
    };
    ready.send(Ok(())).ok();
    drive(inbox, wake, &mut stream);
}

fn drive(inbox: &Receiver<Signal>, wake: HANDLE, stream: &mut impl Stream) {
    loop {
        let events = [stream.ready(), wake];
        unsafe { WaitForMultipleObjects(&events, false, WAIT_MS) };
        let mut reopen = false;
        for signal in inbox.try_iter() {
            match signal {
                Signal::Stop => return,
                Signal::DefaultChanged => reopen = true,
            }
        }
        if reopen {
            stream.reopen();
        }
        stream.service();
    }
}
