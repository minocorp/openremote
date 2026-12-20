#[cfg(windows)]
mod client;
mod policy;
#[cfg(windows)]
mod server;
#[cfg(windows)]
mod stream;
#[cfg(windows)]
mod transport;

#[cfg(windows)]
pub(crate) use self::client::open_with_retry;
#[cfg(windows)]
pub use self::server::{PipeCaller, PipeListener};
#[cfg(windows)]
pub use self::stream::PipeStream;
#[cfg(windows)]
pub use self::transport::{AgentPipe, AppPipe};
