#![forbid(unsafe_code)]

mod agent;
mod link;

pub use agent::{AgentRoots, export_fakes};
pub use link::{PeerLink, answer, roots};
