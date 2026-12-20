#[cfg(windows)]
mod caps;
#[cfg(windows)]
mod convert;
#[cfg(any(windows, test))]
mod geometry;
#[cfg(any(windows, test))]
mod headers;
#[cfg(any(windows, test))]
mod output;
#[cfg(windows)]
mod picture;
#[cfg(any(windows, test))]
mod profile;
#[cfg(windows)]
mod queues;
#[cfg(any(windows, test))]
mod rate;
#[cfg(any(windows, test))]
mod references;
#[cfg(windows)]
mod resources;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod stream;
#[cfg(any(windows, test))]
mod tools;

#[cfg(windows)]
pub(crate) use stream::{limits, open};
