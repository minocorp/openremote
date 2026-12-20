use std::io;

use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

pub(crate) const HOST_NODE: &str = "nMACMINI1";
pub(crate) const HOST_STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2"],"Online":true},"Peer":{},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
pub(crate) const VIEWER_STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nAIR1","HostName":"MacBook Air","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.1"],"Online":true},"Peer":{"nodekey:mini":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2"],"Online":true,"CurAddr":"100.64.0.2:41641"}},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const WHOIS: &str = r#"{"Node":{"StableID":"nAIR1","User":1001},"UserProfile":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"},"CapMap":null}"#;
const RUNNING: &str = "{\"State\":6}\n";

#[derive(Debug)]
pub(crate) struct Daemon(pub(crate) &'static str);

impl LocalApiConnector for Daemon {
    fn connect(&self) -> ConnectFuture<'_> {
        let status = self.0;
        Box::pin(async move {
            let (client, server) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve(server, status));
            Ok(LocalApiConnection {
                stream: Box::new(client),
                token: None,
            })
        })
    }
}

async fn serve(mut io: DuplexStream, status: &'static str) -> io::Result<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if io.read(&mut byte).await? == 0 {
            return Ok(());
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    if head.contains("/localapi/v0/watch-ipn-bus") {
        io.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n",
        )
        .await?;
        io.write_all(format!("{:x}\r\n{RUNNING}\r\n", RUNNING.len()).as_bytes())
            .await?;
        io.flush().await?;
        std::future::pending::<()>().await;
    }
    let body = if head.contains("/localapi/v0/whois") {
        WHOIS
    } else {
        status
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    io.write_all(response.as_bytes()).await?;
    io.shutdown().await
}
