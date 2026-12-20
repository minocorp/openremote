use std::{io, path::PathBuf};

use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use tokio::net::UnixStream;

const SOCKETS: [&str; 2] = [
    "/run/tailscale/tailscaled.sock",
    "/var/run/tailscale/tailscaled.sock",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailscaledSocket {
    candidates: Vec<PathBuf>,
}

impl TailscaledSocket {
    pub fn new() -> Self {
        Self {
            candidates: SOCKETS.iter().map(PathBuf::from).collect(),
        }
    }
}

impl Default for TailscaledSocket {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalApiConnector for TailscaledSocket {
    fn connect(&self) -> ConnectFuture<'_> {
        Box::pin(async move {
            let mut last = io::Error::from(io::ErrorKind::NotFound);
            for path in &self.candidates {
                match UnixStream::connect(path).await {
                    Ok(stream) => {
                        return Ok(LocalApiConnection {
                            stream: Box::new(stream),
                            token: None,
                        });
                    }
                    Err(error) => last = error,
                }
            }
            Err(last)
        })
    }
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::UnixListener,
    };

    use super::*;

    #[test]
    fn the_systemd_socket_is_tried_before_the_legacy_var_run_path() {
        assert_eq!(
            TailscaledSocket::new().candidates,
            vec![
                PathBuf::from("/run/tailscale/tailscaled.sock"),
                PathBuf::from("/var/run/tailscale/tailscaled.sock")
            ]
        );
    }

    #[tokio::test]
    async fn a_missing_socket_falls_through_to_the_next_candidate_without_a_token() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tailscaled.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let connector = TailscaledSocket {
            candidates: vec![dir.path().join("missing.sock"), path],
        };
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(b"ok").await.unwrap();
        });
        let mut connection = connector.connect().await.unwrap();
        assert_eq!(connection.token, None);
        let mut reply = [0; 2];
        connection.stream.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"ok");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn no_socket_at_all_reports_the_last_failure() {
        let dir = tempfile::tempdir().unwrap();
        let connector = TailscaledSocket {
            candidates: vec![dir.path().join("missing.sock")],
        };
        let error = connector.connect().await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
