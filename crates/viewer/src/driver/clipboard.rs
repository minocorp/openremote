use std::fmt;
use std::sync::mpsc::{self, Sender};
use std::thread;

use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

use super::link::Internal;
use crate::error::ViewerError;
use crate::session::SessionEvent;
use crate::transfer::TransferEvent;

type Job = Box<dyn FnOnce(&mut dyn ClipboardBackend) + Send>;

#[derive(Clone)]
pub(crate) struct ClipboardThread {
    jobs: Sender<Job>,
}

impl fmt::Debug for ClipboardThread {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("ClipboardThread").finish_non_exhaustive()
    }
}

impl ClipboardThread {
    pub(crate) fn spawn(mut backend: Box<dyn ClipboardBackend>) -> Result<Self, ViewerError> {
        let (jobs, received) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("openremote-clipboard".into())
            .spawn(move || {
                while let Ok(job) = received.recv() {
                    job(backend.as_mut());
                }
            })?;
        Ok(Self { jobs })
    }

    fn run(&self, job: impl FnOnce(&mut dyn ClipboardBackend) + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }

    pub(crate) fn watch(&self, on: bool, internal: UnboundedSender<Internal>) {
        self.run(move |backend| {
            if on {
                let _ = backend.watch(Box::new(Sink { internal }));
            } else {
                backend.unwatch();
            }
        });
    }

    pub(crate) fn promise(&self, formats: Vec<ClipboardFormat>, internal: UnboundedSender<Internal>) {
        self.run(move |backend| {
            let _ = backend.promise(&formats, Box::new(Provider { internal }));
        });
    }

    pub(crate) async fn read(&self, format: ClipboardFormat) -> Option<ClipboardData> {
        let (reply, answer) = oneshot::channel();
        self.run(move |backend| {
            let _ = reply.send(backend.read(format).ok());
        });
        answer.await.ok().flatten()
    }
}

struct Sink {
    internal: UnboundedSender<Internal>,
}

impl ClipboardSink for Sink {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        let event = SessionEvent::Transfer(TransferEvent::LocalCopied(formats));
        let _ = self.internal.send(Internal::event(event));
    }
}

struct Provider {
    internal: UnboundedSender<Internal>,
}

impl ClipboardProvider for Provider {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.internal
            .send(Internal::PasteWanted { format, reply })
            .map_err(|_| CallError::Disconnected)?;
        answer.recv().ok().flatten().ok_or(CallError::NotFound)
    }
}
