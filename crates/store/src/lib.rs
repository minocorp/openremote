#![forbid(unsafe_code)]

mod atomic;
mod document;
mod error;
mod paths;
mod secrets;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use atomic::write_atomic;
pub use document::{Document, Format, Migration, load, save};
pub use error::StoreError;
pub use paths::Paths;
pub use secrets::SecretStore;
