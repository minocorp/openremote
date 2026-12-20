use openremote_media::{CallError, HostInput, InputBackend, InputPolicy, input_backend_remote};

#[derive(Debug)]
pub struct ServiceInput {
    agent: input_backend_remote::Client,
    secure_attention: fn() -> Result<(), CallError>,
}

impl ServiceInput {
    pub(super) const fn new(
        agent: input_backend_remote::Client,
        secure_attention: fn() -> Result<(), CallError>,
    ) -> Self {
        Self {
            agent,
            secure_attention,
        }
    }
}

impl InputBackend for ServiceInput {
    fn policy(&self) -> InputPolicy {
        self.agent.policy()
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        self.agent.inject(input)
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        self.agent.type_text(text)
    }

    fn release_all(&mut self) {
        self.agent.release_all();
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        (self.secure_attention)()
    }
}
