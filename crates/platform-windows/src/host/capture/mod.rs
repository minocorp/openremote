#[cfg(windows)]
mod duplication;
#[cfg(windows)]
mod graphics;
#[cfg(windows)]
mod output;
pub(crate) mod policy;
#[cfg(windows)]
mod pool;
#[cfg(windows)]
mod scaler;
#[cfg(windows)]
mod screen;
#[cfg(windows)]
mod system_cursor;

#[cfg(windows)]
pub(crate) use output::DisplayOutput;
#[cfg(windows)]
pub(crate) use screen::{Captured, ScreenCapture};
