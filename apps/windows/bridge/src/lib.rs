#![cfg(windows)]
#![forbid(unsafe_code)]

mod clipboard;
mod logging;
mod platform;
mod unavailable;

openremote_ffi::export_platform!(platform::windows_platform);
