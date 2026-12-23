mod app;
mod proof;

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use tokio::net::{TcpStream, UnixStream};

pub use app::tailscale_app_url;

const STANDALONE: &str = "/Library/Tailscale";
const OPEN_SOURCE_SOCKET: &str = "/var/run/tailscaled.socket";
const LSOF: &str = "/usr/sbin/lsof";
const LOOPBACK: &str = "127.0.0.1";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Endpoint {
    Tcp { port: u16, token: String },
    Unix(PathBuf),
}

#[derive(Debug)]
pub struct TailscaleConnector {
    standalone: PathBuf,
    socket: PathBuf,
    app_store: bool,
    endpoint: Mutex<Option<Endpoint>>,
}

impl TailscaleConnector {
    pub fn new() -> Self {
        Self::at(Path::new(STANDALONE), Path::new(OPEN_SOURCE_SOCKET), true)
    }

    fn at(standalone: &Path, socket: &Path, app_store: bool) -> Self {
        Self {
            standalone: standalone.to_path_buf(),
            socket: socket.to_path_buf(),
            app_store,
            endpoint: Mutex::new(None),
        }
    }

    fn cached(&self) -> Option<Endpoint> {
        self.endpoint
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn remember(&self, endpoint: Option<Endpoint>) {
        *self.endpoint.lock().unwrap_or_else(PoisonError::into_inner) = endpoint;
    }

    async fn discover(&self) -> io::Result<Endpoint> {
        if let Some(endpoint) = self.standalone_endpoint() {
            return Ok(endpoint);
        }
        if self.socket.exists() {
            return Ok(Endpoint::Unix(self.socket.clone()));
        }
        if self.app_store
            && let Some((port, token)) = app_store_proof().await
        {
            return Ok(Endpoint::Tcp { port, token });
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no running Tailscale was found",
        ))
    }

    fn standalone_endpoint(&self) -> Option<Endpoint> {
        let target = std::fs::read_link(self.standalone.join("ipnport")).ok()?;
        let port = proof::port(&target.to_string_lossy())?;
        let token = [
            format!("sameuserproof-ro-{port}"),
            format!("sameuserproof-{port}"),
        ]
        .iter()
        .find_map(|name| {
            std::fs::read_to_string(self.standalone.join(name))
                .ok()
                .and_then(|text| proof::token(&text))
        })?;
        Some(Endpoint::Tcp { port, token })
    }
}

impl Default for TailscaleConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl LocalApiConnector for TailscaleConnector {
    fn connect(&self) -> ConnectFuture<'_> {
        Box::pin(async move {
            if let Some(endpoint) = self.cached()
                && let Ok(connection) = open(&endpoint).await
            {
                return Ok(connection);
            }
            self.remember(None);
            let endpoint = self.discover().await?;
            let connection = open(&endpoint).await?;
            self.remember(Some(endpoint));
            Ok(connection)
        })
    }
}

async fn open(endpoint: &Endpoint) -> io::Result<LocalApiConnection> {
    Ok(match endpoint {
        Endpoint::Tcp { port, token } => LocalApiConnection {
            stream: Box::new(TcpStream::connect((LOOPBACK, *port)).await?),
            token: Some(token.clone()),
        },
        Endpoint::Unix(path) => LocalApiConnection {
            stream: Box::new(UnixStream::connect(path).await?),
            token: None,
        },
    })
}

async fn app_store_proof() -> Option<(u16, String)> {
    let user = format!("-u{}", unsafe { libc::getuid() });
    let output = tokio::process::Command::new(LSOF)
        .args(["-n", "-a", &user, "-c", "IPNExtension", "-F"])
        .output()
        .await
        .ok()?;
    proof::from_lsof(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::net::{TcpListener, UnixListener};

    use super::*;

    fn standalone_dir(port: u16, proofs: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(port.to_string(), dir.path().join("ipnport")).unwrap();
        for (name, token) in proofs {
            std::fs::write(dir.path().join(name.replace("PORT", &port.to_string())), token).unwrap();
        }
        dir
    }

    async fn loopback() -> (TcpListener, u16) {
        let listener = TcpListener::bind((LOOPBACK, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    #[tokio::test]
    async fn the_standalone_app_is_reached_on_loopback_with_its_read_only_token() {
        let (listener, port) = loopback().await;
        let dir = standalone_dir(
            port,
            &[
                ("sameuserproof-ro-PORT", "read-only\n"),
                ("sameuserproof-PORT", "full\n"),
            ],
        );
        let connector = TailscaleConnector::at(dir.path(), &dir.path().join("none.socket"), false);
        let (connection, accepted) = tokio::join!(connector.connect(), listener.accept());
        assert_eq!(connection.unwrap().token.as_deref(), Some("read-only"));
        assert!(accepted.is_ok());
    }

    #[tokio::test]
    async fn the_full_token_is_used_when_no_read_only_one_exists() {
        let (listener, port) = loopback().await;
        let dir = standalone_dir(port, &[("sameuserproof-PORT", "full")]);
        let connector = TailscaleConnector::at(dir.path(), &dir.path().join("none.socket"), false);
        let (connection, _) = tokio::join!(connector.connect(), listener.accept());
        assert_eq!(connection.unwrap().token.as_deref(), Some("full"));
    }

    #[tokio::test]
    async fn the_open_source_daemon_is_reached_over_its_socket_without_a_token() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("tailscaled.socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let connector = TailscaleConnector::at(&dir.path().join("missing"), &socket, false);
        let (connection, accepted) = tokio::join!(connector.connect(), listener.accept());
        assert_eq!(connection.unwrap().token, None);
        assert!(accepted.is_ok());
    }

    #[tokio::test]
    async fn nothing_running_is_reported_as_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let connector = TailscaleConnector::at(dir.path(), &dir.path().join("none.socket"), false);
        let error = connector.connect().await.err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn a_moved_daemon_is_found_again_after_the_old_endpoint_fails() {
        let (first, first_port) = loopback().await;
        let dir = standalone_dir(first_port, &[("sameuserproof-ro-PORT", "one")]);
        let connector = TailscaleConnector::at(dir.path(), &dir.path().join("none.socket"), false);
        let (connection, _) = tokio::join!(connector.connect(), first.accept());
        assert_eq!(connection.unwrap().token.as_deref(), Some("one"));
        drop(first);
        let (second, second_port) = loopback().await;
        std::fs::remove_file(dir.path().join("ipnport")).unwrap();
        std::os::unix::fs::symlink(second_port.to_string(), dir.path().join("ipnport")).unwrap();
        std::fs::write(dir.path().join(format!("sameuserproof-ro-{second_port}")), "two").unwrap();
        let (connection, _) = tokio::join!(connector.connect(), second.accept());
        assert_eq!(connection.unwrap().token.as_deref(), Some("two"));
    }

    #[tokio::test]
    #[ignore = "talks to the Tailscale running on this Mac; asserts only that status succeeds"]
    async fn the_running_tailscale_answers_status() {
        let api = openremote_tailnet::LocalApi::new(Arc::new(TailscaleConnector::new()));
        assert!(api.status().await.is_ok());
    }
}
