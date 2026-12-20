#[cfg(feature = "biometric")]
mod hello;
mod logs;
mod paths;
mod pipe;
mod secrets;
mod security;
#[cfg(windows)]
mod tailscale;

#[cfg(all(windows, feature = "biometric"))]
pub use self::hello::HelloKey;
pub use self::logs::{LogLimits, RotatingLog, app_log_dir, service_log_dir};
pub use self::paths::WindowsPaths;
#[cfg(windows)]
pub use self::pipe::{AgentPipe, AppPipe, PipeCaller, PipeListener, PipeStream};
pub use self::secrets::app_secret_dir;
#[cfg(windows)]
pub use self::secrets::{DpapiSecretStore, HostKeyStore};
#[cfg(windows)]
pub use self::tailscale::TailscalePipe;
