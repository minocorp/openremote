#![deny(unsafe_code)]

mod agent;
#[cfg(any(windows, test))]
#[cfg_attr(windows, allow(unsafe_code))]
mod clipboard;
#[cfg(any(windows, test))]
mod clock;
#[cfg(any(windows, test))]
#[cfg_attr(windows, allow(unsafe_code))]
mod common;
#[cfg(any(windows, test))]
#[cfg_attr(windows, allow(unsafe_code))]
mod device;
#[cfg(any(windows, test))]
mod display_id;
mod error;
#[cfg(any(windows, test))]
#[cfg_attr(windows, allow(unsafe_code))]
mod gpu;
#[cfg(any(windows, test))]
#[cfg_attr(windows, allow(unsafe_code))]
mod host;
#[cfg(windows)]
#[allow(unsafe_code)]
mod service;
#[cfg(any(windows, test))]
#[cfg_attr(windows, allow(unsafe_code))]
mod viewer;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win;

pub use agent::{AgentBackends, AgentClients, ServiceInput, connect_agent, serve_agent};
#[cfg(windows)]
pub use clipboard::WindowsClipboardBackend;
#[cfg(all(windows, feature = "biometric"))]
pub use common::HelloKey;
#[cfg(windows)]
pub use common::{
    AgentPipe, AppPipe, DpapiSecretStore, HostKeyStore, PipeCaller, PipeListener, PipeStream, TailscalePipe,
};
#[cfg(any(windows, test))]
pub use common::{LogLimits, RotatingLog, WindowsPaths, app_log_dir, app_secret_dir, service_log_dir};
#[cfg(any(windows, test))]
pub use device::PrimaryScreen;
#[cfg(windows)]
pub use device::{device_name, preferred_languages, primary_screen, session_user_languages};
pub use error::WindowsError;
#[cfg(windows)]
pub use host::audio::{WasapiOutputFactory, WindowsAudioBackend};
#[cfg(windows)]
pub use host::display::WindowsDisplayBackend;
#[cfg(windows)]
pub use host::input::{WindowsInputBackend, send_secure_attention};
#[cfg(windows)]
pub use host::system::WindowsSystemBackend;
#[cfg(windows)]
pub use host::{agent_backends, stream::WindowsStreamBackend};
#[cfg(windows)]
pub use service::{AgentProcess, active_console_session, current_session, launch_agent};
#[cfg(windows)]
pub use viewer::present::D3d12PresenterFactory;
#[cfg(windows)]
pub use win::clock::monotonic_us;
