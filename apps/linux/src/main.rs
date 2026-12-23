#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
mod args;
#[cfg(target_os = "linux")]
mod capsule;
#[cfg(target_os = "linux")]
mod card;
#[cfg(target_os = "linux")]
mod cursor;
#[cfg(target_os = "linux")]
mod fixture;
#[cfg(target_os = "linux")]
#[allow(dead_code)]
mod generated {
    pub(crate) mod tokens;
}
#[cfg(target_os = "linux")]
mod guide;
#[cfg(target_os = "linux")]
mod home;
#[cfg(target_os = "linux")]
mod input;
#[cfg(target_os = "linux")]
mod link;
#[cfg(target_os = "linux")]
mod logging;
#[cfg(target_os = "linux")]
mod notify;
#[cfg(target_os = "linux")]
mod platform;
#[cfg(target_os = "linux")]
mod problem;
#[cfg(target_os = "linux")]
mod qr;
#[cfg(target_os = "linux")]
mod session;
#[cfg(target_os = "linux")]
mod settings;
#[cfg(target_os = "linux")]
mod setup;
#[cfg(target_os = "linux")]
mod store;
#[cfg(target_os = "linux")]
mod tools;
#[cfg(target_os = "linux")]
mod words;

#[cfg(target_os = "linux")]
fn main() -> gtk::glib::ExitCode {
    store::run(&args::parse(std::env::args()))
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
