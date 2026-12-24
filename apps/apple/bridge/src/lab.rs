use std::env;
use std::io::{self, IoSliceMut};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use openremote_transport::{Network, SystemNetwork};
use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, Runtime as _, TokioRuntime, UdpPoller};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

const ROUTES: &str = "OPENREMOTE_LAB";
const NAME: &str = "OPENREMOTE_LAB_NAME";
const VIEWER: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1));
const RUNNING: &str = "{\"State\":6}\n";
const WHOIS: &str = r#"{"Node":{"StableID":"nPHONE1CNTRL","User":1001},"UserProfile":{"ID":1001,"LoginName":"me@example.com","DisplayName":"지은"},"CapMap":null}"#;

pub(crate) fn network() -> Arc<dyn Network> {
    match env::var(ROUTES) {
        Ok(text) => Arc::new(Lab { routes: Arc::new(routes(&text)) }),
        Err(_) => Arc::new(SystemNetwork),
    }
}

pub(crate) fn daemon() -> Option<Arc<dyn LocalApiConnector>> {
    env::var(ROUTES).ok()?;
    let name = env::var(NAME).unwrap_or_else(|_| "Mac mini".to_owned());
    let node = |id: &str, name: &str, ip: &str| {
        format!(r#"{{"ID":"{id}","HostName":"{name}","DNSName":"{id}.example.ts.net.","OS":"macOS","UserID":1001,"TailscaleIPs":["{ip}"],"Online":true}}"#)
    };
    let (own, peers) = if env::var_os("OPENREMOTE_LAB_VIEWER").is_some() {
        (node("nBOOK1CNTRL", &name, "100.64.0.1"), format!(r#""nodekey:a1":{}"#, node("nMACMINI1CNTRL", "Mac mini", "100.64.0.2")))
    } else {
        (node("nMACMINI1CNTRL", &name, "100.64.0.2"), String::new())
    };
    Some(Arc::new(Daemon(format!(
        r#"{{"BackendState":"Running","Self":{own},"Peer":{{{peers}}},"User":{{"1001":{{"ID":1001,"LoginName":"me@example.com","DisplayName":"지은"}}}}}}"#
    ))))
}

fn routes(text: &str) -> Vec<(IpAddr, IpAddr)> {
    text.split(',')
        .filter_map(|pair| {
            let (tailnet, real) = pair.split_once('=')?;
            Some((tailnet.parse().ok()?, real.parse().ok()?))
        })
        .collect()
}

#[derive(Debug)]
struct Lab {
    routes: Arc<Vec<(IpAddr, IpAddr)>>,
}

impl Network for Lab {
    fn bind(&self, address: SocketAddr) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, address.port()))?;
        let port = socket.local_addr()?.port();
        let ip = if address.ip().is_unspecified() { VIEWER } else { address.ip() };
        Ok(Arc::new(Translated {
            inner: TokioRuntime.wrap_udp_socket(socket)?,
            tailnet: SocketAddr::new(ip, port),
            routes: self.routes.clone(),
        }))
    }
}

#[derive(Debug)]
struct Translated {
    inner: Arc<dyn AsyncUdpSocket>,
    tailnet: SocketAddr,
    routes: Arc<Vec<(IpAddr, IpAddr)>>,
}

impl AsyncUdpSocket for Translated {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        self.inner.clone().create_io_poller()
    }

    fn try_send(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        let Some(real) = self.routes.iter().find(|route| route.0 == transmit.destination.ip()) else {
            return Ok(());
        };
        self.inner.try_send(&Transmit {
            destination: SocketAddr::new(real.1, transmit.destination.port()),
            src_ip: None,
            ..*transmit
        })
    }

    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let count = ready!(self.inner.poll_recv(cx, bufs, meta))?;
        for received in &mut meta[..count] {
            let real = received.addr.ip();
            if let Some(route) = self.routes.iter().find(|route| route.1 == real) {
                received.addr.set_ip(route.0);
            }
            received.dst_ip = None;
        }
        Poll::Ready(Ok(count))
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.tailnet)
    }

    fn max_transmit_segments(&self) -> usize {
        self.inner.max_transmit_segments()
    }

    fn max_receive_segments(&self) -> usize {
        self.inner.max_receive_segments()
    }

    fn may_fragment(&self) -> bool {
        self.inner.may_fragment()
    }
}

#[derive(Debug)]
struct Daemon(String);

impl LocalApiConnector for Daemon {
    fn connect(&self) -> ConnectFuture<'_> {
        let status = self.0.clone();
        Box::pin(async move {
            let (client, server) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve(server, status));
            Ok(LocalApiConnection { stream: Box::new(client), token: None })
        })
    }
}

async fn serve(mut io: DuplexStream, status: String) -> io::Result<()> {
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
        io.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n").await?;
        io.write_all(format!("{:x}\r\n{RUNNING}\r\n", RUNNING.len()).as_bytes()).await?;
        io.flush().await?;
        std::future::pending::<()>().await;
    }
    let body = if head.contains("/localapi/v0/whois") { WHOIS.to_owned() } else { status };
    io.write_all(
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )
    .await?;
    io.shutdown().await
}
