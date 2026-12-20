use openremote_media::CallError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppleError {
    #[error("{call} failed with status {status}")]
    Os { call: &'static str, status: i32 },
    #[error("{0} is unavailable")]
    Unavailable(&'static str),
    #[error("timed out waiting for {0}")]
    TimedOut(&'static str),
    #[error("the bitstream is malformed")]
    Bitstream,
    #[error("screen recording permission is missing")]
    ScreenPermission,
}

impl AppleError {
    pub(crate) fn check(call: &'static str, status: i32) -> Result<(), Self> {
        if status == 0 {
            Ok(())
        } else {
            Err(Self::Os { call, status })
        }
    }
}

impl From<AppleError> for CallError {
    fn from(error: AppleError) -> Self {
        match error {
            AppleError::ScreenPermission => Self::PermissionDenied,
            AppleError::TimedOut(_) => Self::TimedOut,
            AppleError::Unavailable(_) => Self::Unsupported,
            other => Self::Failed(other.to_string()),
        }
    }
}
