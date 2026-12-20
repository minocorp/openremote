use std::sync::Arc;

use openremote_media::{AudioBackend, AudioSink, CallError};
use parking_lot::Mutex;

use super::{forward::Forward, seat::Seat};

#[derive(Default)]
pub(super) struct AudioSlot {
    agent: Seat<dyn AudioBackend>,
    capturing: Option<Arc<dyn AudioSink>>,
}

impl AudioSlot {
    pub(super) fn attach(&mut self, agent: Box<dyn AudioBackend>) {
        let agent = self.agent.seat(agent);
        if let Some(sink) = &self.capturing
            && let Err(error) = agent.start(Forward::boxed(sink))
        {
            tracing::warn!(%error, "the new agent could not capture sound");
        }
    }

    pub(super) fn detach(&mut self) {
        self.agent.vacate();
    }
}

pub(super) struct RelayedAudio(pub(super) Arc<Mutex<AudioSlot>>);

impl AudioBackend for RelayedAudio {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        let sink: Arc<dyn AudioSink> = Arc::from(sink);
        let mut slot = self.0.lock();
        slot.capturing = Some(Arc::clone(&sink));
        slot.agent.call(|agent| agent.start(Forward::boxed(&sink)))
    }

    fn stop(&mut self) {
        let mut slot = self.0.lock();
        slot.capturing = None;
        slot.agent.tell(AudioBackend::stop);
    }
}
