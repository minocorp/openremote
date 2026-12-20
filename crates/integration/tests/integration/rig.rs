use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use openremote_host::{HostPlatform, Network, Reply, Request, Runtime, SetupSteps};
use openremote_media::{CallError, Clock};
use openremote_proto::ipc::{Backend, HostStatus, Readiness, SetupStep};
use openremote_proto::wire::Os;
use openremote_store::testing::{DirPaths, MemorySecretStore};
use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use openremote_testkit::{
    FakeAudio, FakeClipboard, FakeDisplays, FakeInput, FakeStream, FakeSystem, PathProfile, SimPair,
    SimSocket, tokio_clock,
};
use quinn::AsyncUdpSocket;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::clock::{eventually, let_tasks_run};

pub(crate) const HOST_NODE: &str = "nMACMINI1";
const STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2"],"Online":true},"Peer":{},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const RUNNING: &str = "{\"State\":6}\n";
const TICK: Duration = Duration::from_millis(1);
const HOST_SEED: [u8; 32] = [1; 32];
const HOST_CLOCK_START_US: u64 = 7_000_000_000;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Device {
    pub(crate) addr: SocketAddr,
    pub(crate) node: &'static str,
    pub(crate) name: &'static str,
    user: i64,
    login: &'static str,
    grants: &'static str,
}

const fn tailnet(last: u8) -> SocketAddr {
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(100, 64, 0, last), 50_000))
}

pub(crate) const IPAD: Device = Device {
    addr: tailnet(1),
    node: "nIPAD1",
    name: "iPad",
    user: 1001,
    login: "alice@example.com",
    grants: "null",
};

pub(crate) const LAPTOP: Device = Device {
    addr: tailnet(3),
    node: "nLAPTOP2",
    name: "MacBook Air",
    user: 1001,
    login: "alice@example.com",
    grants: "null",
};

pub(crate) const GUEST: Device = Device {
    addr: tailnet(4),
    node: "nGUEST3",
    name: "Guest iPad",
    user: 2002,
    login: "bob@example.com",
    grants: r#"{"minocorp.io/cap/openremote":[{"role":"view"}]}"#,
};

impl Device {
    fn whois(&self) -> String {
        format!(
            r#"{{"Node":{{"StableID":"{}","User":{}}},"UserProfile":{{"ID":{},"LoginName":"{}","DisplayName":"{}"}},"CapMap":{}}}"#,
            self.node, self.user, self.user, self.login, self.login, self.grants
        )
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Fakes {
    pub(crate) stream: FakeStream,
    pub(crate) input: FakeInput,
    pub(crate) displays: FakeDisplays,
    pub(crate) audio: FakeAudio,
    pub(crate) clipboard: FakeClipboard,
    pub(crate) system: FakeSystem,
    pub(crate) free_bytes: Option<u64>,
}

struct Daemon;

impl LocalApiConnector for Daemon {
    fn connect(&self) -> ConnectFuture<'_> {
        Box::pin(async {
            let (client, server) = tokio::io::duplex(1 << 16);
            tokio::spawn(answer(server));
            Ok(LocalApiConnection {
                stream: Box::new(client),
                token: None,
            })
        })
    }
}

async fn answer(mut io: DuplexStream) -> io::Result<()> {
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
        [IPAD, LAPTOP, GUEST]
            .into_iter()
            .find(|device| head.contains(&device.addr.ip().to_string()))
            .map_or_else(|| "{}".to_owned(), |device| device.whois())
    } else {
        STATUS.to_owned()
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    io.write_all(response.as_bytes()).await?;
    io.shutdown().await
}

struct Simulated(Arc<SimSocket>);

impl Network for Simulated {
    fn bind(&self, _: SocketAddr) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        Ok(self.0.clone())
    }

    fn rng_seed(&self) -> Option<[u8; 32]> {
        Some(HOST_SEED)
    }
}

struct NoSetup;

impl SetupSteps for NoSetup {
    fn run(&mut self, _: SetupStep) -> Result<(), CallError> {
        Ok(())
    }
}

pub(crate) struct Rig {
    pub(crate) pair: SimPair,
    pub(crate) runtime: Runtime,
    pub(crate) fakes: Fakes,
    pub(crate) downloads: TempDir,
    pub(crate) base: Instant,
    pub(crate) clock: Clock,
    _state: TempDir,
    ticker: JoinHandle<()>,
}

impl Rig {
    pub(crate) async fn start(seed: u64, path: PathProfile) -> Self {
        Self::start_with(seed, path, Fakes::default()).await
    }

    pub(crate) async fn start_with(seed: u64, path: PathProfile, fakes: Fakes) -> Self {
        let pair = SimPair::new(seed, path);
        let state = tempfile::tempdir().unwrap();
        let downloads = tempfile::tempdir().unwrap();
        let base = Instant::now();
        let clock = tokio_clock(HOST_CLOCK_START_US).in_lockstep();
        let runtime =
            Runtime::start(platform(&pair, &fakes, &clock, state.path(), downloads.path())).unwrap();
        assert_eq!(runtime.request(Request::SetEnabled(true)).await, Reply::Done);
        let ticker = tokio::spawn(capture(fakes.stream.clone(), clock.clone()));
        let rig = Self {
            pair,
            runtime,
            fakes,
            downloads,
            base,
            clock,
            _state: state,
            ticker,
        };
        eventually(Duration::from_secs(5), "the host becomes ready", || {
            rig.status().readiness == i32::from(Readiness::Ready)
        })
        .await;
        rig
    }

    pub(crate) fn status(&self) -> HostStatus {
        self.runtime.status()
    }

    pub(crate) fn socket_for(&self, device: Device) -> Arc<SimSocket> {
        if device.addr == self.pair.viewer.addr() {
            self.pair.viewer.clone()
        } else {
            self.pair.net.bind(device.addr)
        }
    }

    pub(crate) fn set_path(&self, device: Device, path: PathProfile) {
        self.pair
            .net
            .set_path_between(device.addr, self.pair.host.addr(), path);
    }

    pub(crate) async fn stop(self) {
        self.ticker.abort();
        self.runtime.shutdown().await;
    }
}

async fn capture(stream: FakeStream, clock: Clock) {
    loop {
        tokio::time::sleep(TICK).await;
        stream.tick(clock.now_us());
        let_tasks_run().await;
    }
}

fn platform(pair: &SimPair, fakes: &Fakes, clock: &Clock, state: &Path, downloads: &Path) -> HostPlatform {
    HostPlatform {
        stream: Box::new(fakes.stream.clone()),
        input: Box::new(fakes.input.clone()),
        displays: Box::new(fakes.displays.clone()),
        audio: Box::new(fakes.audio.clone()),
        clipboard: Box::new(fakes.clipboard.clone()),
        system: Box::new(fakes.system.clone()),
        setup: Box::new(NoSetup),
        local_api: Arc::new(Daemon),
        network: Arc::new(Simulated(pair.host.clone())),
        clock: clock.clone(),
        paths: Arc::new(DirPaths::new(state).with_free_bytes(fakes.free_bytes)),
        secrets: Arc::new(MemorySecretStore::default()),
        downloads: Some(downloads.to_path_buf()),
        device_name: "Mac mini".to_owned(),
        device_os: Os::Macos,
        backend: Backend::Macos,
        unsupported: None,
        app_version: "1.0.0".to_owned(),
    }
}
