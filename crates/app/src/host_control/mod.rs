#[cfg(feature = "in-process-host")]
mod in_process;
mod ipc;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use openremote_proto::ipc::{HostStatus, app_message, hostd_message};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::error::HostControlError;

#[cfg(feature = "in-process-host")]
pub use self::in_process::InProcessHost;
pub use self::ipc::IpcHost;

pub type HostFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait HostControl: Send + Sync {
    fn request(
        &self,
        request: app_message::Msg,
    ) -> HostFuture<'_, Result<hostd_message::Msg, HostControlError>>;

    fn shutdown(&self) -> HostFuture<'_, ()>;
}

pub trait HostConnector: Send + Sync {
    fn connect(&self) -> HostFuture<'_, Result<HostConnection, HostControlError>>;
}

pub struct HostConnection {
    pub control: Arc<dyn HostControl>,
    pub statuses: UnboundedReceiver<HostStatus>,
}

impl fmt::Debug for HostConnection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("HostConnection").finish_non_exhaustive()
    }
}
