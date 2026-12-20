use std::fmt;
use std::sync::Arc;

use openremote_host::{HostPlatform, Runtime};
use parking_lot::Mutex;
use tokio::sync::mpsc;

use super::{HostConnection, HostConnector, HostControl, HostFuture};
use crate::error::HostControlError;
use openremote_proto::ipc::{app_message, hostd_message};

pub struct InProcessHost {
    platform: Mutex<Option<HostPlatform>>,
}

impl fmt::Debug for InProcessHost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InProcessHost")
            .field("started", &self.platform.lock().is_none())
            .finish()
    }
}

impl InProcessHost {
    pub fn new(platform: HostPlatform) -> Self {
        Self {
            platform: Mutex::new(Some(platform)),
        }
    }
}

impl HostConnector for InProcessHost {
    fn connect(&self) -> HostFuture<'_, Result<HostConnection, HostControlError>> {
        let platform = self.platform.lock().take();
        Box::pin(async move {
            let platform = platform.ok_or(HostControlError::AlreadyStarted)?;
            let runtime =
                Runtime::start(platform).map_err(|error| HostControlError::Start(error.to_string()))?;
            let (sender, statuses) = mpsc::unbounded_channel();
            let mut updates = runtime.subscribe();
            let _ = sender.send(updates.snapshot());
            tokio::spawn(async move {
                while let Some(status) = updates.next().await {
                    if sender.send(status).is_err() {
                        break;
                    }
                }
            });
            Ok(HostConnection {
                control: Arc::new(InProcessControl {
                    runtime: Mutex::new(Some(Arc::new(runtime))),
                }),
                statuses,
            })
        })
    }
}

#[derive(Debug)]
struct InProcessControl {
    runtime: Mutex<Option<Arc<Runtime>>>,
}

impl HostControl for InProcessControl {
    fn request(
        &self,
        request: app_message::Msg,
    ) -> HostFuture<'_, Result<hostd_message::Msg, HostControlError>> {
        let runtime = self.runtime.lock().clone();
        Box::pin(async move {
            let runtime = runtime.ok_or(HostControlError::Stopped)?;
            Ok(runtime.serve_ipc(request).await)
        })
    }

    fn shutdown(&self) -> HostFuture<'_, ()> {
        let runtime = self.runtime.lock().take().and_then(Arc::into_inner);
        Box::pin(async move {
            if let Some(runtime) = runtime {
                runtime.shutdown().await;
            }
        })
    }
}
