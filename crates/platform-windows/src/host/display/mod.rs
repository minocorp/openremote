#[cfg(windows)]
mod active;
#[cfg(windows)]
mod adapter;
#[cfg(any(windows, test))]
mod arrangement;
#[cfg(windows)]
mod backend;
#[cfg(any(windows, test))]
mod changes;
#[cfg(windows)]
mod config;
#[cfg(windows)]
mod dpi;
#[cfg(any(windows, test))]
mod metrics;
#[cfg(any(windows, test))]
mod mode_choice;
#[cfg(windows)]
mod modes;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod records;
#[cfg(windows)]
mod snapshot;
#[cfg(any(windows, test))]
mod vdd;
#[cfg(windows)]
mod watch;

#[cfg(windows)]
pub use backend::WindowsDisplayBackend;
