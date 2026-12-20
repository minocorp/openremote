use std::sync::Arc;

use openremote_media::CallError;
use openremote_proto::ipc::SetupStep;

use super::portal::Portal;
use crate::host::SetupRunner;

pub(crate) struct PortalSetup {
    portal: Arc<Portal>,
}

impl PortalSetup {
    pub(crate) const fn new(portal: Arc<Portal>) -> Self {
        Self { portal }
    }
}

impl SetupRunner for PortalSetup {
    fn run(&mut self, step: SetupStep) -> Result<(), CallError> {
        match step {
            SetupStep::PortalConsent => Ok(self.portal.ask_consent()?),
            _ => Err(CallError::Unsupported),
        }
    }
}
