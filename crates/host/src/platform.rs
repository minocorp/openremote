use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use openremote_media::{
    AudioBackend, CallError, ClipboardBackend, Clock, DisplayBackend, InputBackend, StreamBackend,
    SystemBackend,
};
use openremote_proto::ipc::{Backend, SetupStep, UnsupportedReason};
use openremote_proto::wire::Os;
use openremote_store::{Paths, SecretStore};
use openremote_tailnet::LocalApiConnector;
use openremote_transport::Network;

pub trait SetupSteps: Send {
    fn run(&mut self, step: SetupStep) -> Result<(), CallError>;
}

pub struct HostPlatform {
    pub stream: Box<dyn StreamBackend>,
    pub input: Box<dyn InputBackend>,
    pub displays: Box<dyn DisplayBackend>,
    pub audio: Box<dyn AudioBackend>,
    pub clipboard: Box<dyn ClipboardBackend>,
    pub system: Box<dyn SystemBackend>,
    pub setup: Box<dyn SetupSteps>,
    pub local_api: Arc<dyn LocalApiConnector>,
    pub network: Arc<dyn Network>,
    pub clock: Clock,
    pub paths: Arc<dyn Paths>,
    pub secrets: Arc<dyn SecretStore>,
    pub downloads: Option<PathBuf>,
    pub device_name: String,
    pub device_os: Os,
    pub backend: Backend,
    pub unsupported: Option<UnsupportedReason>,
    pub app_version: String,
}

impl fmt::Debug for HostPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostPlatform")
            .field("device_os", &self.device_os)
            .field("backend", &self.backend)
            .field("unsupported", &self.unsupported)
            .field("app_version", &self.app_version)
            .finish_non_exhaustive()
    }
}
