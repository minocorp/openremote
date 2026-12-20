#![forbid(unsafe_code)]

mod audio;
mod driver;
mod error;
mod host;
mod input;
mod link;
mod probe;
mod problem;
mod session;
mod stats;
mod stream;
mod transfer;
mod version;
mod watch;

pub use driver::{Connector, Prober, SessionDeps, SessionHandle, WatchHandle};
pub use error::ViewerError;
pub use host::{HostRecord, IdentitySource, KeyboardPrefs, KnownHosts};
pub use input::{ShellInput, SurfacePoint};
pub use link::ViewerInfo;
pub use probe::ProbeOutcome;
pub use problem::{EndCause, Problem, Side, card_problem, session_notice};
pub use session::{Command, CursorUpdate, Phase, SessionConfig, Update};
pub use stats::{LatencySplit, STATS_CAPACITY, StatsRing, StatsSample};
pub use transfer::TransferProgress;
pub use watch::WatchUpdate;

pub use openremote_transport::{Identity, Network, ResolveFuture, SystemNetwork};
