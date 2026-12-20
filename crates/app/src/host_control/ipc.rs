use std::fmt;
use std::sync::Arc;

use openremote_ipc::{Client, IpcError, IpcTransport};
use openremote_proto::ipc::{Subscribe, app_message, hostd_message};
use tokio::sync::mpsc;

use super::{HostConnection, HostConnector, HostControl, HostFuture};
use crate::error::HostControlError;

pub struct IpcHost<T> {
    transport: T,
}

impl<T> fmt::Debug for IpcHost<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("IpcHost").finish_non_exhaustive()
    }
}

impl<T: IpcTransport> IpcHost<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }
}

impl<T: IpcTransport> HostConnector for IpcHost<T> {
    fn connect(&self) -> HostFuture<'_, Result<HostConnection, HostControlError>> {
        Box::pin(async move {
            let stream = self
                .transport
                .connect()
                .await
                .map_err(HostControlError::Unreachable)?;
            let (client, mut events) = Client::open(stream);
            let first = client
                .request(app_message::Msg::Subscribe(Subscribe {}))
                .await
                .map_err(|error| failed(&error))?;
            let hostd_message::Msg::Status(status) = first else {
                return Err(HostControlError::Refused(Box::new(first)));
            };
            let (sender, statuses) = mpsc::unbounded_channel();
            let _ = sender.send(status);
            tokio::spawn(async move {
                while let Some(event) = events.next().await {
                    if let hostd_message::Msg::Status(status) = event
                        && sender.send(status).is_err()
                    {
                        break;
                    }
                }
            });
            Ok(HostConnection {
                control: Arc::new(IpcControl { client }),
                statuses,
            })
        })
    }
}

#[derive(Debug)]
struct IpcControl {
    client: Client,
}

impl HostControl for IpcControl {
    fn request(
        &self,
        request: app_message::Msg,
    ) -> HostFuture<'_, Result<hostd_message::Msg, HostControlError>> {
        Box::pin(async move { self.client.request(request).await.map_err(|error| failed(&error)) })
    }

    fn shutdown(&self) -> HostFuture<'_, ()> {
        Box::pin(async {})
    }
}

fn failed(error: &IpcError) -> HostControlError {
    HostControlError::Ipc(error.to_string())
}
