#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use openremote_app::{Core, Device, Language, Network, Platform, ResolveFuture, WallClock};
use openremote_host::{HostPlatform, Reply, Request, Runtime, SetupSteps};
use openremote_media::{CallError, StreamBackend};
use openremote_proto::ipc::{Backend, Readiness, SetupStep};
use openremote_proto::{ui, wire};
use openremote_store::testing::{DirPaths, MemorySecretStore};
use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use openremote_testkit::{
    FakeAudio, FakeClipboard, FakeDisplays, FakeInput, FakePresenterFactory, FakeStream, FakeSystem,
    PathProfile, SimNet, SimSocket, tokio_clock,
};
use openremote_viewer::KnownHosts;
use quinn::AsyncUdpSocket;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(5);
const HOST_CLOCK_START_US: u64 = 7_000_000_000;
const PHONE_CLOCK_START_US: u64 = 9_000_000_000;
const WALL_CLOCK_US: i64 = 1_797_612_000_000_000;
const MINI: &str = "nMACMINI1";
const BOX: &str = "nLINUXBOX1";
const MINI_STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2","fd7a:115c:a1e0::2"],"Online":true},"Peer":{"nodekey:box":{"ID":"nLINUXBOX1","HostName":"Linux box","OS":"linux","UserID":1001,"TailscaleIPs":["100.64.0.3"],"Online":true},"nodekey:phone":{"ID":"nPHONE1","HostName":"iPhone","OS":"iOS","UserID":1001,"TailscaleIPs":["100.64.0.1"],"Online":true}},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const MINI_ALONE: &str = r#"{"BackendState":"Running","Self":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2"],"Online":true},"Peer":{},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const BOX_STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nLINUXBOX1","HostName":"Linux box","OS":"linux","UserID":1001,"TailscaleIPs":["100.64.0.3"],"Online":true},"Peer":{},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const WHOIS: &str = r#"{"Node":{"StableID":"nPHONE1","User":1001},"UserProfile":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"},"CapMap":null}"#;
const RUNNING: &str = "{\"State\":6}\n";

struct Daemon(Arc<str>);

impl LocalApiConnector for Daemon {
    fn connect(&self) -> ConnectFuture<'_> {
        let status = self.0.clone();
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

async fn serve(mut io: DuplexStream, status: Arc<str>) -> io::Result<()> {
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
        &status
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    io.write_all(response.as_bytes()).await?;
    io.shutdown().await
}

struct Simulated {
    socket: Arc<SimSocket>,
    names: Vec<(&'static str, IpAddr)>,
}

impl Simulated {
    fn new(socket: Arc<SimSocket>) -> Arc<Self> {
        Arc::new(Self {
            socket,
            names: Vec::new(),
        })
    }
}

impl Network for Simulated {
    fn bind(&self, _: SocketAddr) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        Ok(self.socket.clone())
    }

    fn resolve<'a>(&'a self, name: &'a str) -> ResolveFuture<'a> {
        let found = self
            .names
            .iter()
            .filter(|(known, _)| *known == name)
            .map(|&(_, address)| address)
            .collect();
        Box::pin(async move { Ok(found) })
    }
}

struct NoSetup;

impl SetupSteps for NoSetup {
    fn run(&mut self, _: SetupStep) -> Result<(), CallError> {
        Ok(())
    }
}

fn host_platform(socket: Arc<SimSocket>, status: &str, name: &str, root: &Path) -> HostPlatform {
    HostPlatform {
        stream: Box::new(FakeStream::default()),
        input: Box::new(FakeInput::default()),
        displays: Box::new(FakeDisplays::default()),
        audio: Box::new(FakeAudio::default()),
        clipboard: Box::new(FakeClipboard::default()),
        system: Box::new(FakeSystem::default()),
        setup: Box::new(NoSetup),
        local_api: Arc::new(Daemon(status.into())),
        network: Simulated::new(socket),
        clock: tokio_clock(HOST_CLOCK_START_US),
        paths: Arc::new(DirPaths::new(root)),
        secrets: Arc::new(MemorySecretStore::default()),
        downloads: None,
        device_name: name.to_owned(),
        device_os: wire::Os::Macos,
        backend: Backend::Macos,
        unsupported: None,
        app_version: "1.0.0".to_owned(),
    }
}

fn phone_platform(network: Arc<Simulated>, root: &Path) -> Platform {
    Platform {
        device: Device {
            name: "iPhone".to_owned(),
            os: wire::Os::Ios,
            app_version: "1.0.0".to_owned(),
            decode_caps: FakeStream::default().caps(),
            screen: wire::Screen::default(),
        },
        language: Language::En,
        presenters: Arc::new(FakePresenterFactory::default()),
        audio: None,
        clipboard: None,
        local_api: None,
        network,
        clock: tokio_clock(PHONE_CLOCK_START_US),
        wall_clock: WallClock::new(|| WALL_CLOCK_US),
        paths: Arc::new(DirPaths::new(root)),
        secrets: Arc::new(MemorySecretStore::default()),
        biometric: None,
        host: None,
        survey: None,
    }
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    timeout(WAIT, future).await.expect("it happened in time")
}

async fn ready_host(socket: Arc<SimSocket>, status: &str, name: &str, root: &Path) -> Runtime {
    let runtime = Runtime::start(host_platform(socket, status, name, root)).unwrap();
    assert_eq!(runtime.request(Request::SetEnabled(true)).await, Reply::Done);
    let mut updates = runtime.subscribe();
    let mut current = runtime.status();
    while current.readiness != i32::from(Readiness::Ready) || current.pairing_url.is_empty() {
        match timeout(WAIT, updates.next()).await {
            Ok(Some(next)) => current = next,
            _ => panic!("{current:?}"),
        }
    }
    runtime
}

struct Phone {
    core: Core,
    messages: UnboundedReceiver<ui::FromCore>,
}

impl Phone {
    fn start(network: Arc<Simulated>, root: &Path) -> Self {
        let (sender, messages) = unbounded_channel();
        let core = Core::new(phone_platform(network, root), move |message| {
            let _ = sender.send(message);
        })
        .unwrap();
        let phone = Self { core, messages };
        phone.send(ui::intent::Intent::Visibility(ui::Visibility {
            home_visible: true,
            app_active: true,
        }));
        phone
    }

    fn send(&self, value: ui::intent::Intent) {
        self.core.send(ui::Intent { intent: Some(value) });
    }

    async fn until(&mut self, wanted: impl Fn(&ui::AppState) -> bool) -> ui::AppState {
        let mut last = None;
        let found = timeout(WAIT, async {
            loop {
                if let Some(ui::from_core::Message::State(state)) =
                    self.messages.recv().await.expect("the core is running").message
                {
                    if wanted(&state) {
                        return state;
                    }
                    last = Some(state);
                }
            }
        })
        .await;
        found.unwrap_or_else(|_| panic!("the last state was {last:#?}"))
    }
}

async fn remembered(root: &Path, node: &str) -> openremote_viewer::HostRecord {
    let path = KnownHosts::path(&DirPaths::new(root));
    within(async {
        loop {
            if let Ok(hosts) = openremote_store::load::<KnownHosts>(&path)
                && let Some(record) = hosts.hosts.get(node)
            {
                return record.clone();
            }
            tokio::time::sleep(POLL).await;
        }
    })
    .await
}

fn code_key(url: &str) -> &str {
    url.split_once("&k=").map(|(_, key)| key).unwrap()
}

fn card<'a>(state: &'a ui::AppState, id: &str) -> Option<&'a ui::Machine> {
    state.machines.iter().find(|machine| machine.id == id)
}

fn online(state: &ui::AppState, id: &str) -> bool {
    card(state, id).is_some_and(|machine| {
        machine.primary_action.is_some()
            && machine
                .menu
                .as_ref()
                .is_some_and(|menu| menu.forget_host_key.is_some())
    })
}

fn problem_title(state: &ui::AppState) -> &str {
    state
        .pairing
        .as_ref()
        .and_then(|pairing| pairing.problem.as_ref())
        .map_or("", |problem| problem.title.as_str())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_pairs_with_the_code_a_host_shows_and_finds_the_other_computer_through_its_directory() {
    let net = SimNet::new(21, PathProfile::IDEAL);
    let roots = [(); 3].map(|()| tempfile::tempdir().unwrap());
    let mini = ready_host(
        net.bind("100.64.0.2:41900".parse().unwrap()),
        MINI_STATUS,
        "Mac mini",
        roots[0].path(),
    )
    .await;
    let linux = ready_host(
        net.bind("100.64.0.3:41900".parse().unwrap()),
        BOX_STATUS,
        "Linux box",
        roots[1].path(),
    )
    .await;
    let mut phone = Phone::start(
        Simulated::new(net.bind("100.64.0.1:50000".parse().unwrap())),
        roots[2].path(),
    );

    let empty = phone.until(|state| state.pairing.is_some()).await;
    assert_eq!(empty.machines, Vec::new());
    assert_eq!(empty.tailnet, i32::from(ui::TailnetStatus::Unavailable));

    let code = mini.status().pairing_url;
    phone.send(ui::intent::Intent::Pair(code.clone()));
    let both = phone
        .until(|state| online(state, MINI) && online(state, BOX))
        .await;
    assert_eq!(card(&both, MINI).unwrap().name, "Mac mini");
    assert_eq!(card(&both, BOX).unwrap().name, "Linux box");
    assert!(card(&both, "nPHONE1").is_none());
    assert_eq!(both.pairing.unwrap(), ui::Pairing::default());

    let paired = remembered(roots[2].path(), MINI).await;
    assert_eq!(paired.address, Some("100.64.0.2".parse().unwrap()));
    assert_eq!(paired.pin.unwrap().to_string(), code_key(&code));
    let found = remembered(roots[2].path(), BOX).await;
    assert_eq!(found.address, Some("100.64.0.3".parse().unwrap()));
    assert!(found.pin.is_some());

    phone.core.shutdown();
    mini.shutdown().await;
    linux.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_adds_a_computer_by_its_magicdns_name_and_refuses_a_code_with_the_wrong_key() {
    let net = SimNet::new(22, PathProfile::IDEAL);
    let roots = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let mini = ready_host(
        net.bind("100.64.0.2:41900".parse().unwrap()),
        MINI_ALONE,
        "Mac mini",
        roots[0].path(),
    )
    .await;
    let network = Arc::new(Simulated {
        socket: net.bind("100.64.0.1:50000".parse().unwrap()),
        names: vec![("mac-mini", "100.64.0.2".parse().unwrap())],
    });
    let mut phone = Phone::start(network, roots[1].path());

    let code = mini.status().pairing_url;
    let other = "A".repeat(43);
    assert_ne!(code_key(&code), other);
    phone.send(ui::intent::Intent::Pair(code.replace(code_key(&code), &other)));
    let refused = phone
        .until(|state| {
            state
                .pairing
                .as_ref()
                .is_some_and(|pairing| pairing.problem.is_some())
        })
        .await;
    assert!(
        problem_title(&refused).ends_with("doesn’t match this code, so it wasn’t added"),
        "{}",
        problem_title(&refused)
    );

    phone.send(ui::intent::Intent::AddMachineByName("unknown-name".to_owned()));
    phone
        .until(|state| problem_title(state) == "Couldn’t find a computer named unknown-name")
        .await;

    phone.send(ui::intent::Intent::AddMachineByName("Mac-Mini".to_owned()));
    let added = phone.until(|state| online(state, MINI)).await;
    assert_eq!(card(&added, MINI).unwrap().name, "Mac mini");
    let record = remembered(roots[1].path(), MINI).await;
    assert_eq!(record.pin.unwrap().to_string(), code_key(&code));
    assert_eq!(record.address, Some("100.64.0.2".parse().unwrap()));

    phone.core.shutdown();
    mini.shutdown().await;
}
