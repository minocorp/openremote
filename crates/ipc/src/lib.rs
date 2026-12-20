#![forbid(unsafe_code)]

mod app;
mod channel;
mod correlator;
mod daemon;
mod envelope;
mod error;
mod peer;
#[cfg(test)]
mod testing;
mod transport;

pub use app::{Client, Events};
pub use daemon::{Connection, Notifier};
pub use error::IpcError;
pub use peer::{Peer, PeerInbox};
pub use transport::{Access, Caller, IpcListener, IpcTransport, Refusal};
