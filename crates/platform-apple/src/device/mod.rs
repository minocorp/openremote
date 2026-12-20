#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "ios")]
pub use ios::{device_name, device_os, main_screen};
#[cfg(target_os = "macos")]
pub use mac::{device_name, device_os, main_screen};
