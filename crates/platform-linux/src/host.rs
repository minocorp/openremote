use std::fmt;

use openremote_media::{
    AudioBackend, CallError, ClipboardBackend, DisplayBackend, InputBackend, StreamBackend, SystemBackend,
};
use openremote_proto::ipc::{Backend, SetupStep, UnsupportedReason};

pub struct HostBackends {
    pub stream: Box<dyn StreamBackend>,
    pub input: Box<dyn InputBackend>,
    pub displays: Box<dyn DisplayBackend>,
    pub audio: Box<dyn AudioBackend>,
    pub clipboard: Box<dyn ClipboardBackend>,
    pub system: Box<dyn SystemBackend>,
    pub setup: Box<dyn SetupRunner>,
    pub backend: Backend,
    pub unsupported: Option<UnsupportedReason>,
}

impl fmt::Debug for HostBackends {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HostBackends")
            .field("backend", &self.backend)
            .field("unsupported", &self.unsupported)
            .finish_non_exhaustive()
    }
}

pub trait SetupRunner: Send {
    fn run(&mut self, step: SetupStep) -> Result<(), CallError>;
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoSetup;

impl SetupRunner for NoSetup {
    fn run(&mut self, _step: SetupStep) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}
