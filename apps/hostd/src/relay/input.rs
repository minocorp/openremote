use std::sync::Arc;

use openremote_media::{CallError, HostInput, InputBackend, InputPolicy};
use parking_lot::Mutex;

use super::seat::Seat;

pub(super) struct RelayedInput(pub(super) Arc<Mutex<Seat<dyn InputBackend>>>);

impl InputBackend for RelayedInput {
    fn policy(&self) -> InputPolicy {
        self.0.lock().ask(InputBackend::policy)
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        self.0.lock().call(|agent| agent.inject(input))
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        self.0.lock().call(|agent| agent.type_text(text))
    }

    fn release_all(&mut self) {
        self.0.lock().tell(InputBackend::release_all);
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        self.0.lock().call(InputBackend::secure_attention)
    }
}
