use std::net::SocketAddr;
use std::sync::Arc;

use futures::StreamExt;
use openremote_tailnet::{ConnectFuture, LocalApi, LocalApiConnection, LocalApiConnector};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PIPE_BYTES: usize = 1 << 16;
const END_OF_HEAD: &[u8] = b"\r\n\r\n";

#[derive(Debug)]
struct Daemon {
    response: Arc<[u8]>,
}

impl Daemon {
    fn answering(body: &[u8]) -> Self {
        let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", body.len());
        Self {
            response: [head.as_bytes(), body].concat().into(),
        }
    }
}

impl LocalApiConnector for Daemon {
    fn connect(&self) -> ConnectFuture<'_> {
        let (client, mut server) = tokio::io::duplex(PIPE_BYTES);
        let response = Arc::clone(&self.response);
        tokio::spawn(async move {
            let mut request = Vec::new();
            while !request
                .windows(END_OF_HEAD.len())
                .any(|window| window == END_OF_HEAD)
            {
                if matches!(server.read_buf(&mut request).await, Ok(0) | Err(_)) {
                    return;
                }
            }
            if server.write_all(&response).await.is_ok() {
                let _ = server.read_to_end(&mut request).await;
            }
        });
        Box::pin(async move {
            Ok(LocalApiConnection {
                stream: Box::new(client),
                token: None,
            })
        })
    }
}

pub(crate) fn run(body: &[u8]) {
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(async {
        let api = LocalApi::new(Arc::new(Daemon::answering(body)));
        let _ = api.status().await;
        let _ = api.whois(SocketAddr::from(([100, 64, 0, 1], 41_641))).await;
        if let Ok(mut events) = api.watch().await {
            while events.next().await.is_some() {}
        }
    });
}
