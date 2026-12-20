#[cfg(windows)]
mod assembly;
pub(crate) mod audio;
pub(crate) mod capture;
pub(crate) mod cursor;
pub(crate) mod dirty;
pub(crate) mod display;
pub(crate) mod encode;
pub(crate) mod input;
pub(crate) mod probe;
pub(crate) mod stream;
pub(crate) mod system;
pub(crate) mod tiles;
pub(crate) mod visibility;

#[cfg(windows)]
pub use assembly::agent_backends;
