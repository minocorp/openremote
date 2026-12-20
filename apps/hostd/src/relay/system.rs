use std::sync::Arc;

use openremote_media::{CallError, IndicatorInfo, SystemBackend, SystemSink, SystemState};
use parking_lot::Mutex;

use super::{forward::Forward, seat::Seat};

#[derive(Default)]
pub(super) struct SystemSlot {
    agent: Seat<dyn SystemBackend>,
    watching: Option<Arc<dyn SystemSink>>,
    awake: bool,
    indicator: Option<IndicatorInfo>,
}

impl SystemSlot {
    pub(super) fn attach(&mut self, agent: Box<dyn SystemBackend>) {
        let agent = self.agent.seat(agent);
        if let Some(sink) = &self.watching {
            agent.watch(Forward::boxed(sink));
            sink.changed(agent.state());
        }
        if self.awake {
            agent.hold_awake(true);
        }
        if self.indicator.is_some() {
            agent.set_indicator(self.indicator.clone());
        }
    }

    pub(super) fn detach(&mut self) {
        self.agent.vacate();
    }
}

pub(super) struct RelayedSystem(pub(super) Arc<Mutex<SystemSlot>>);

impl SystemBackend for RelayedSystem {
    fn state(&self) -> SystemState {
        self.0.lock().agent.ask(SystemBackend::state)
    }

    fn watch(&mut self, sink: Box<dyn SystemSink>) {
        let sink: Arc<dyn SystemSink> = Arc::from(sink);
        let mut slot = self.0.lock();
        slot.agent.tell(|agent| agent.watch(Forward::boxed(&sink)));
        slot.watching = Some(sink);
    }

    fn lock_screen(&mut self) -> Result<(), CallError> {
        self.0.lock().agent.call(SystemBackend::lock_screen)
    }

    fn hold_awake(&mut self, on: bool) {
        let mut slot = self.0.lock();
        slot.awake = on;
        slot.agent.tell(|agent| agent.hold_awake(on));
    }

    fn set_indicator(&mut self, indicator: Option<IndicatorInfo>) {
        let mut slot = self.0.lock();
        slot.indicator.clone_from(&indicator);
        slot.agent.tell(|agent| agent.set_indicator(indicator));
    }
}
