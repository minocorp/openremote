#![cfg(target_vendor = "apple")]
#![forbid(unsafe_code)]

#[cfg(target_os = "ios")]
mod ios;
mod lab;
mod logging;
#[cfg(target_os = "macos")]
mod mac;
mod shared;
mod unavailable;
mod viewer;

#[cfg(target_os = "ios")]
openremote_ffi::export_platform!(ios::ios_platform);
#[cfg(target_os = "macos")]
openremote_ffi::export_platform!(mac::mac_platform);
