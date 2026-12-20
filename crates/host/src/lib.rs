#![forbid(unsafe_code)]

mod audio;
mod checks;
mod conditions;
mod config;
mod control;
mod directory;
mod error;
mod files;
mod input;
mod machine;
mod media;
mod pairing;
mod peers;
mod platform;
mod presence;
mod rate_limit;
mod redacted;
mod roles;
mod runtime;
#[cfg(test)]
mod testing;
mod tokens;
mod uploads;

pub use control::{Reply, Request};
pub use error::HostError;
pub use openremote_transport::{Network, SystemNetwork};
pub use platform::{HostPlatform, SetupSteps};
pub use runtime::{Runtime, StatusUpdates};
