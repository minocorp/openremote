use std::fmt;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use openremote_auth::BiometricKey;
use openremote_media::{AudioOutputFactory, ClipboardBackend, Clock, CodecCaps, PresenterFactory};
use openremote_proto::wire;
use openremote_store::{Paths, SecretStore};
use openremote_tailnet::LocalApiConnector;
pub use openremote_viewer::{Network, ResolveFuture, SystemNetwork};

use crate::Language;
use crate::host_control::HostConnector;
use crate::surroundings::Survey;

pub trait ClipboardFactory: Send + Sync {
    fn open(&self) -> Box<dyn ClipboardBackend>;
}

impl<F> ClipboardFactory for F
where
    F: Fn() -> Box<dyn ClipboardBackend> + Send + Sync,
{
    fn open(&self) -> Box<dyn ClipboardBackend> {
        self()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub os: wire::Os,
    pub app_version: String,
    pub decode_caps: CodecCaps,
    pub screen: wire::Screen,
}

pub struct Platform {
    pub device: Device,
    pub language: Language,
    pub presenters: Arc<dyn PresenterFactory>,
    pub audio: Option<Arc<dyn AudioOutputFactory>>,
    pub clipboard: Option<Arc<dyn ClipboardFactory>>,
    pub local_api: Option<Arc<dyn LocalApiConnector>>,
    pub network: Arc<dyn Network>,
    pub clock: Clock,
    pub wall_clock: WallClock,
    pub paths: Arc<dyn Paths>,
    pub secrets: Arc<dyn SecretStore>,
    pub biometric: Option<Arc<dyn BiometricKey>>,
    pub host: Option<Box<dyn HostConnector>>,
    pub survey: Option<Arc<Survey>>,
}

#[derive(Clone)]
pub struct WallClock(Arc<dyn Fn() -> i64 + Send + Sync>);

impl WallClock {
    pub fn new(now_unix_us: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        Self(Arc::new(now_unix_us))
    }

    pub fn system() -> Self {
        Self::new(system_unix_us)
    }

    pub(crate) fn now_unix_us(&self) -> i64 {
        (self.0)()
    }
}

impl fmt::Debug for WallClock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("WallClock").finish_non_exhaustive()
    }
}

fn system_unix_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_micros()).unwrap_or(i64::MAX))
}

impl fmt::Debug for Platform {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Platform")
            .field("device", &self.device)
            .field("language", &self.language)
            .field("local_api", &self.local_api.is_some())
            .field("host", &self.host.is_some())
            .finish_non_exhaustive()
    }
}
