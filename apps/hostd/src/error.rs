use std::error::Error;

#[derive(Debug, thiserror::Error)]
pub(crate) enum HostdError {
    #[error("the host runtime failed: {0}")]
    Host(#[from] openremote_host::HostError),
    #[error("local IPC failed: {0}")]
    Ipc(#[from] openremote_ipc::IpcError),
    #[error("i/o failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("the operating system refused: {0}")]
    Platform(#[source] Box<dyn Error + Send + Sync>),
}

impl HostdError {
    pub(crate) fn platform(error: impl Error + Send + Sync + 'static) -> Self {
        Self::Platform(Box::new(error))
    }
}
