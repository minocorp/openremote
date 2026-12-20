use openremote_media::CallError;

#[derive(Debug, thiserror::Error)]
pub enum LinuxError {
    #[error("{0} is not available on this desktop")]
    Unavailable(&'static str),
    #[error("the user has not allowed {0}")]
    NotAllowed(&'static str),
    #[error("{0} failed: {1}")]
    Failed(&'static str, String),
    #[error("i/o failed")]
    Io(#[from] std::io::Error),
    #[error("storing failed")]
    Store(#[from] openremote_store::StoreError),
}

impl LinuxError {
    pub(crate) fn failed(what: &'static str, error: impl std::fmt::Display) -> Self {
        Self::Failed(what, error.to_string())
    }
}

impl From<LinuxError> for CallError {
    fn from(error: LinuxError) -> Self {
        match error {
            LinuxError::Unavailable(_) => Self::Unsupported,
            LinuxError::NotAllowed(_) => Self::PermissionDenied,
            other => Self::Failed(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_become_the_call_errors_the_host_core_understands() {
        assert_eq!(
            CallError::from(LinuxError::Unavailable("virtual monitors")),
            CallError::Unsupported
        );
        assert_eq!(
            CallError::from(LinuxError::NotAllowed("screen capture")),
            CallError::PermissionDenied
        );
        assert_eq!(
            CallError::from(LinuxError::failed("locking", "no session")),
            CallError::Failed("locking failed: no session".to_owned())
        );
    }
}
