use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};

use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;

pub(crate) enum Reply {
    Json(u16, String),
    Raw(&'static [u8]),
    Stream(mpsc::UnboundedReceiver<Vec<u8>>),
    Refuse,
}

#[derive(Default)]
pub(crate) struct FakeDaemon {
    token: Option<String>,
    replies: Mutex<VecDeque<Reply>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl FakeDaemon {
    pub(crate) fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
        Self {
            replies: Mutex::new(replies.into_iter().collect()),
            ..Self::default()
        }
    }

    pub(crate) fn with_token(self, token: &str) -> Self {
        Self {
            token: Some(token.to_owned()),
            ..self
        }
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    pub(crate) fn request_line(&self) -> String {
        self.requests()
            .first()
            .and_then(|head| head.lines().next())
            .unwrap_or_default()
            .to_owned()
    }

    pub(crate) fn header(&self, name: &str) -> Option<String> {
        let head = self.requests().first()?.clone();
        head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim().to_owned())
        })
    }
}

impl LocalApiConnector for FakeDaemon {
    fn connect(&self) -> ConnectFuture<'_> {
        let reply = self.replies.lock().unwrap().pop_front();
        let requests = Arc::clone(&self.requests);
        let token = self.token.clone();
        Box::pin(async move {
            let reply = match reply {
                None | Some(Reply::Refuse) => return Err(io::ErrorKind::ConnectionRefused.into()),
                Some(reply) => reply,
            };
            let (client, server) = tokio::io::duplex(1 << 16);
            tokio::spawn(async move { serve(server, reply, requests).await.ok() });
            Ok(LocalApiConnection {
                stream: Box::new(client),
                token,
            })
        })
    }
}

async fn serve(mut io: DuplexStream, reply: Reply, requests: Arc<Mutex<Vec<String>>>) -> io::Result<()> {
    let head = read_head(&mut io).await?;
    requests.lock().unwrap().push(head);
    match reply {
        Reply::Json(status, body) => {
            let response = format!(
                "HTTP/1.1 {status} Fake\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            io.write_all(response.as_bytes()).await?;
        }
        Reply::Raw(bytes) => io.write_all(bytes).await?,
        Reply::Stream(mut feed) => {
            io.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n",
            )
            .await?;
            while let Some(chunk) = feed.recv().await {
                io.write_all(format!("{:x}\r\n", chunk.len()).as_bytes()).await?;
                io.write_all(&chunk).await?;
                io.write_all(b"\r\n").await?;
            }
            io.write_all(b"0\r\n\r\n").await?;
        }
        Reply::Refuse => {}
    }
    io.shutdown().await
}

async fn read_head(io: &mut DuplexStream) -> io::Result<String> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if io.read(&mut byte).await? == 0 {
            break;
        }
        head.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}
