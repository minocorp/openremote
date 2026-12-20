use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use tokio::net::windows::named_pipe::ClientOptions;

use super::pipe::open_with_retry;

const TAILSCALED_PIPE: &str = r"\\.\pipe\ProtectedPrefix\Administrators\Tailscale\tailscaled";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TailscalePipe;

impl LocalApiConnector for TailscalePipe {
    fn connect(&self) -> ConnectFuture<'_> {
        Box::pin(async {
            let pipe = open_with_retry(|| ClientOptions::new().open(TAILSCALED_PIPE)).await?;
            Ok(LocalApiConnection {
                stream: Box::new(pipe),
                token: None,
            })
        })
    }
}
