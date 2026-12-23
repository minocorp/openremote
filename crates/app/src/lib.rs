#![forbid(unsafe_code)]

mod app;
mod boundary;
mod diagnostics;
mod discovery;
mod driver;
mod error;
#[cfg(test)]
mod fixtures;
mod help;
mod host_control;
mod notice;
mod pairing;
mod platform;
mod problem;
mod publish;
mod remedy;
mod settings;
mod setup;
mod surroundings;

pub use boundary::Core;
pub use error::{AppError, HostControlError, SurfaceError};
#[cfg(feature = "in-process-host")]
pub use host_control::InProcessHost;
pub use host_control::{HostConnection, HostConnector, HostControl, HostFuture, IpcHost};
pub use openremote_text::{Language, preferred_language, text};
pub use platform::{ClipboardFactory, Device, Network, Platform, ResolveFuture, SystemNetwork, WallClock};
pub use surroundings::{Surroundings, Survey};
