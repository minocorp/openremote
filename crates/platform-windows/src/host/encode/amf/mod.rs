#[cfg(any(windows, test))]
mod abi;
#[cfg(windows)]
mod encoder;
#[cfg(windows)]
mod object;
#[cfg(any(windows, test))]
mod properties;
#[cfg(windows)]
mod runtime;

#[cfg(windows)]
pub(crate) use encoder::{limits, open};
