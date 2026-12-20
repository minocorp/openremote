use std::sync::Arc;

use openremote_media::{Arrangement, CallError, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink};
use parking_lot::Mutex;

use super::{forward::Forward, seat::Seat};

#[derive(Default)]
pub(super) struct DisplaySlot {
    agent: Seat<dyn DisplayBackend>,
    watching: Option<Arc<dyn DisplaySink>>,
}

impl DisplaySlot {
    pub(super) fn attach(&mut self, agent: Box<dyn DisplayBackend>) {
        let agent = self.agent.seat(agent);
        if let Some(sink) = &self.watching {
            agent.watch(Forward::boxed(sink));
            sink.changed(agent.displays());
        }
    }

    pub(super) fn detach(&mut self) {
        self.agent.vacate();
    }
}

pub(super) struct RelayedDisplays(pub(super) Arc<Mutex<DisplaySlot>>);

impl DisplayBackend for RelayedDisplays {
    fn displays(&self) -> Vec<DisplayInfo> {
        self.0.lock().agent.ask(DisplayBackend::displays)
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        let sink: Arc<dyn DisplaySink> = Arc::from(sink);
        let mut slot = self.0.lock();
        slot.agent.tell(|agent| agent.watch(Forward::boxed(&sink)));
        slot.watching = Some(sink);
    }

    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        self.0.lock().agent.call(|agent| agent.set_mode(id, mode))
    }

    fn create_virtual(&mut self, mode: DisplayMode) -> Result<u32, CallError> {
        self.0.lock().agent.call(|agent| agent.create_virtual(mode))
    }

    fn resize_virtual(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        self.0.lock().agent.call(|agent| agent.resize_virtual(id, mode))
    }

    fn destroy_virtual(&mut self, id: u32) {
        self.0.lock().agent.tell(|agent| agent.destroy_virtual(id));
    }

    fn snapshot(&self) -> Arrangement {
        self.0.lock().agent.ask(DisplayBackend::snapshot)
    }

    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError> {
        self.0.lock().agent.call(|agent| agent.restore(arrangement))
    }
}
