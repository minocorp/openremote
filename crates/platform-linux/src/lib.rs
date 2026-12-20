#![deny(unsafe_code)]

#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod caps_cache;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod conditions;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod consent;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod cursor;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod damage;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod display_id;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod error;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod headers;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod image;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod indicator;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod keys;
#[cfg(unix)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod mime;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod pcm;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod pointer;
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod scroll;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod session;

#[cfg(target_os = "linux")]
mod absent;
#[cfg(target_os = "linux")]
mod bus;
#[cfg(target_os = "linux")]
mod capture;
#[cfg(target_os = "linux")]
mod clock;
#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
mod encode;
#[cfg(target_os = "linux")]
mod frame;
#[cfg(target_os = "linux")]
mod gtk_clipboard;
#[cfg(target_os = "linux")]
#[cfg(test)]
mod gtk_thread;
#[cfg(target_os = "linux")]
mod host;
#[cfg(target_os = "linux")]
mod ipc;
#[cfg(target_os = "linux")]
mod journald;
#[cfg(target_os = "linux")]
mod pipewire;
#[cfg(target_os = "linux")]
mod pointer_warp;
#[cfg(target_os = "linux")]
mod portal_io;
#[cfg(target_os = "linux")]
mod rtkit;
#[cfg(target_os = "linux")]
mod secrets;
#[cfg(target_os = "linux")]
mod stream;
#[cfg(target_os = "linux")]
mod system_mode;
#[cfg(target_os = "linux")]
mod tailscale;
#[cfg(target_os = "linux")]
mod viewer;
#[cfg(target_os = "linux")]
mod wlroots;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(unix)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]
mod xdg;

#[cfg(target_os = "linux")]
pub use clock::monotonic_us;
#[cfg(target_os = "linux")]
pub use desktop::{HostOptions, open_host};
pub use error::LinuxError;
#[cfg(target_os = "linux")]
pub use gtk_clipboard::GtkClipboard;
#[cfg(target_os = "linux")]
pub use host::{HostBackends, SetupRunner};
#[cfg(target_os = "linux")]
pub use ipc::{UnixCaller, UnixSocketListener, UnixSocketTransport};
#[cfg(target_os = "linux")]
pub use journald::journald_layer;
#[cfg(target_os = "linux")]
pub use pipewire::PipeWireAudioOutputFactory;
#[cfg(target_os = "linux")]
pub use pointer_warp::PointerWarp;
#[cfg(target_os = "linux")]
pub use secrets::FileSecretStore;
pub use session::{LinuxBackend, SessionFacts, SessionType, select_backend};
#[cfg(target_os = "linux")]
pub use system_mode::open_system_host;
#[cfg(target_os = "linux")]
pub use tailscale::TailscaledSocket;
#[cfg(target_os = "linux")]
pub use viewer::{GtkPresenterFactory, decode_caps};
#[cfg(unix)]
pub use xdg::LinuxPaths;
