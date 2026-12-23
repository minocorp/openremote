#![cfg(target_vendor = "apple")]

mod annexb;
#[cfg(target_os = "macos")]
mod audio;
#[cfg(target_os = "macos")]
pub mod bench;
mod bundle;
#[cfg(target_os = "macos")]
mod capture;
mod cf;
mod clipboard;
mod color;
#[cfg(target_os = "macos")]
mod cursor;
mod decoder;
mod device;
#[cfg(target_os = "macos")]
mod dirty;
#[cfg(target_os = "macos")]
mod display_ids;
#[cfg(target_os = "macos")]
mod displays;
mod enclave;
#[cfg(target_os = "macos")]
mod encoder;
mod error;
#[cfg(target_os = "macos")]
mod host;
#[cfg(target_os = "macos")]
mod host_system;
#[cfg(target_os = "macos")]
mod input;
mod keychain;
#[cfg(target_os = "macos")]
mod latest;
mod layout;
mod oslog;
mod overlay;
mod paths;
#[cfg(target_os = "macos")]
mod pattern;
#[cfg(target_os = "macos")]
mod pcm;
#[cfg(target_os = "macos")]
pub mod permissions;
mod pixels;
#[cfg(target_os = "macos")]
mod pointer;
mod presenter;
mod probe;
mod render;
mod sample_queue;
mod speaker;
mod stats;
#[cfg(target_os = "macos")]
mod surface;
#[cfg(target_os = "macos")]
mod symbols;
mod system;
#[cfg(target_os = "macos")]
mod system_settings;
#[cfg(target_os = "macos")]
mod tailscale;

#[cfg(test)]
#[cfg(target_os = "macos")]
mod fixture;
#[cfg(test)]
#[cfg(target_os = "macos")]
mod round_trip;

#[cfg(target_os = "macos")]
pub use audio::ScreenAudioBackend;
pub use bundle::{app_version, keychain_access_group, preferred_languages};
#[cfg(target_os = "ios")]
pub use clipboard::PasteButtonClipboard;
#[cfg(target_os = "macos")]
pub use clipboard::PasteboardClipboard;
pub use device::{device_name, device_os, main_screen};
#[cfg(target_os = "macos")]
pub use displays::MacDisplays;
pub use enclave::SecureEnclaveKey;
pub use error::AppleError;
#[cfg(target_os = "macos")]
pub use host::ScreenStreamBackend;
#[cfg(target_os = "macos")]
pub use host_system::{HostIndicator, MacSystem};
#[cfg(target_os = "macos")]
pub use input::EventInputBackend;
pub use keychain::KeychainSecretStore;
pub use oslog::{LOG_SUBSYSTEM, os_log_layer};
pub use paths::ApplePaths;
#[cfg(target_os = "macos")]
pub use paths::downloads_folder;
pub use presenter::MetalPresenterFactory;
pub use probe::codec_caps;
pub use speaker::EngineAudioOutputFactory;
pub use system::monotonic_us;
#[cfg(target_os = "macos")]
pub use system_settings::{SettingsPane, open_settings, os_version};
#[cfg(target_os = "macos")]
pub use tailscale::{TailscaleConnector, tailscale_app_url};
