#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("storage failed: {0}")]
    Store(#[from] openremote_store::StoreError),
    #[error("the host identity is unusable: {0}")]
    Identity(#[from] openremote_auth::AuthError),
    #[error("TLS setup failed: {0}")]
    Tls(#[from] openremote_transport::TlsError),
    #[error("the Opus encoder refused its settings: {0}")]
    Audio(&'static str),
    #[error("cannot start the backend thread: {0}")]
    Thread(#[source] std::io::Error),
    #[error("the host runtime has stopped")]
    Stopped,
}
