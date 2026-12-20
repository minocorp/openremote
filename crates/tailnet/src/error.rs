use std::io;

use crate::BackendState;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum TailnetError {
    #[error("cannot reach the Tailscale LocalAPI")]
    Unreachable(#[source] io::Error),
    #[error("Tailscale is not running ({0:?})")]
    NotRunning(BackendState),
    #[error("Tailscale needs a login")]
    NeedsLogin,
    #[error("the LocalAPI refused access: {0}")]
    AccessDenied(String),
    #[error("no Tailscale node has that address")]
    PeerNotFound,
    #[error("the LocalAPI answered {status}: {message}")]
    Rejected { status: u16, message: String },
    #[error("the LocalAPI sent a malformed response")]
    BadResponse(#[source] BoxError),
    #[error("cannot build a LocalAPI request")]
    InvalidRequest(#[from] http::Error),
}

impl TailnetError {
    pub(crate) fn connection(error: hyper::Error) -> Self {
        if error.is_parse() || error.is_parse_status() {
            Self::BadResponse(error.into())
        } else {
            Self::Unreachable(io::Error::other(error))
        }
    }

    pub(crate) fn malformed(error: impl Into<BoxError>) -> Self {
        Self::BadResponse(error.into())
    }
}
