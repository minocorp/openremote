use std::io;

use openremote_proto::frame::FrameError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IpcError {
    #[error("the connection is closed")]
    Closed,
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("malformed packet")]
    Malformed,
    #[error("the reply carries no message this side understands")]
    EmptyReply,
    #[error("i/o failed: {0}")]
    Io(io::ErrorKind),
}

impl From<io::Error> for IpcError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset | io::ErrorKind::UnexpectedEof => {
                Self::Closed
            }
            kind => Self::Io(kind),
        }
    }
}

pub(crate) fn ended(reason: IpcError) -> Result<(), IpcError> {
    match reason {
        IpcError::Closed => Ok(()),
        other => Err(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vanished_peer_reads_as_a_closed_connection() {
        let cases = [
            (io::ErrorKind::BrokenPipe, IpcError::Closed),
            (io::ErrorKind::ConnectionReset, IpcError::Closed),
            (io::ErrorKind::UnexpectedEof, IpcError::Closed),
            (
                io::ErrorKind::PermissionDenied,
                IpcError::Io(io::ErrorKind::PermissionDenied),
            ),
            (io::ErrorKind::NotFound, IpcError::Io(io::ErrorKind::NotFound)),
        ];
        for (kind, expected) in cases {
            assert_eq!(IpcError::from(io::Error::from(kind)), expected, "{kind:?}");
        }
    }

    #[test]
    fn only_a_clean_close_ends_without_an_error() {
        assert_eq!(ended(IpcError::Closed), Ok(()));
        assert_eq!(ended(IpcError::Malformed), Err(IpcError::Malformed));
        assert_eq!(
            ended(FrameError::BadLength.into()),
            Err(IpcError::Frame(FrameError::BadLength))
        );
    }
}
