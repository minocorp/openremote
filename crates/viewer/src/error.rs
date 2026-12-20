use openremote_media::CallError;
use openremote_transport::TlsError;

#[derive(Debug, thiserror::Error)]
pub enum ViewerError {
    #[error("TLS setup failed: {0}")]
    Tls(#[from] TlsError),
    #[error("could not start a media thread: {0}")]
    Thread(#[from] std::io::Error),
    #[error("could not create the presenter: {0}")]
    Presenter(#[from] CallError),
    #[error("the session is no longer running")]
    Closed,
}
