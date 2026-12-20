use std::sync::Arc;

use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};
use parking_lot::Mutex;

use super::{forward::Forward, seat::Seat};

#[derive(Clone)]
struct Promise {
    formats: Vec<ClipboardFormat>,
    provider: Arc<dyn ClipboardProvider>,
}

type Promised = Arc<Mutex<Option<Promise>>>;

#[derive(Default)]
pub(super) struct ClipboardSlot {
    agent: Seat<dyn ClipboardBackend>,
    watching: Option<Arc<dyn ClipboardSink>>,
    promised: Promised,
}

impl ClipboardSlot {
    pub(super) fn attach(&mut self, agent: Box<dyn ClipboardBackend>) {
        let agent = self.agent.seat(agent);
        let watched = self
            .watching
            .as_ref()
            .map(|sink| agent.watch(LocalCopies::boxed(&self.promised, sink)));
        let promise = self.promised.lock().clone();
        let promised =
            promise.map(|promise| agent.promise(&promise.formats, Forward::boxed(&promise.provider)));
        if let Some(Err(error)) = watched.into_iter().chain(promised).find(Result::is_err) {
            tracing::warn!(%error, "the new agent could not take over the clipboard");
        }
    }

    pub(super) fn detach(&mut self) {
        self.agent.vacate();
    }
}

struct LocalCopies {
    promised: Promised,
    sink: Arc<dyn ClipboardSink>,
}

impl LocalCopies {
    fn boxed(promised: &Promised, sink: &Arc<dyn ClipboardSink>) -> Box<Self> {
        Box::new(Self {
            promised: Arc::clone(promised),
            sink: Arc::clone(sink),
        })
    }
}

impl ClipboardSink for LocalCopies {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        self.promised.lock().take();
        self.sink.changed(formats);
    }
}

pub(super) struct RelayedClipboard(pub(super) Arc<Mutex<ClipboardSlot>>);

impl ClipboardBackend for RelayedClipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        let sink: Arc<dyn ClipboardSink> = Arc::from(sink);
        let mut slot = self.0.lock();
        let local_copies = LocalCopies::boxed(&slot.promised, &sink);
        slot.watching = Some(sink);
        slot.agent.call(|agent| agent.watch(local_copies))
    }

    fn unwatch(&mut self) {
        let mut slot = self.0.lock();
        slot.watching = None;
        slot.agent.tell(ClipboardBackend::unwatch);
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.0.lock().agent.call(|agent| agent.read(format))
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        let provider: Arc<dyn ClipboardProvider> = Arc::from(provider);
        let mut slot = self.0.lock();
        *slot.promised.lock() = Some(Promise {
            formats: formats.to_vec(),
            provider: Arc::clone(&provider),
        });
        slot.agent
            .call(|agent| agent.promise(formats, Forward::boxed(&provider)))
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let mut slot = self.0.lock();
        slot.agent.call(|agent| agent.write(items))?;
        slot.promised.lock().take();
        Ok(())
    }
}
