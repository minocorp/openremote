#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use openremote_app::{Core, Device, HostConnector, Language, Platform, SurfaceError, WallClock};
use openremote_host::{HostPlatform, Reply, Request, Runtime, SetupSteps};
use openremote_media::{CallError, Clock, Size, StreamBackend, Surface};
use openremote_proto::ipc::{Backend, Readiness, SetupStep};
use openremote_proto::{ui, wire};
use openremote_store::testing::{DirPaths, MemorySecretStore};
use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use openremote_testkit::{
    FakeAudio, FakeClipboard, FakeDisplays, FakeInput, FakePresenterFactory, FakeStream, FakeSystem,
    PathProfile, SimPair, SimSocket, tokio_clock,
};
use openremote_viewer::{HostRecord, KnownHosts};
use quinn::AsyncUdpSocket;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(20);
const HOST_CLOCK_START_US: u64 = 7_000_000_000;
const VIEWER_CLOCK_START_US: u64 = 9_000_000_000;
const WALL_CLOCK_US: i64 = 1_797_612_000_000_000;
const HOST_NODE: &str = "nMACMINI1";
const HOST_STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2"],"Online":true},"Peer":{},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const VIEWER_STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nAIR1","HostName":"MacBook Air","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.1"],"Online":true},"Peer":{"nodekey:mini":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2"],"Online":true,"CurAddr":"100.64.0.2:41641"}},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const OFFLINE_STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nAIR1","HostName":"MacBook Air","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.1"],"Online":true},"Peer":{"nodekey:mini":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2"],"Online":false,"LastSeen":"2026-12-18T13:40:00Z"}},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const WHOIS: &str = r#"{"Node":{"StableID":"nAIR1","User":1001},"UserProfile":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"},"CapMap":null}"#;
const RUNNING: &str = "{\"State\":6}\n";

struct Daemon(&'static str);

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

struct Simulated(Arc<SimSocket>);

impl openremote_host::Network for Simulated {
    fn bind(&self, _: SocketAddr) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        Ok(self.0.clone())
    }
}

struct NoSetup;

impl SetupSteps for NoSetup {
    fn run(&mut self, _: SetupStep) -> Result<(), CallError> {
        Ok(())
    }
}

fn host_platform(pair: &SimPair, stream: &FakeStream, clock: &Clock, root: &Path) -> HostPlatform {
    HostPlatform {
        stream: Box::new(stream.clone()),
        input: Box::new(FakeInput::default()),
        displays: Box::new(FakeDisplays::default()),
        audio: Box::new(FakeAudio::default()),
        clipboard: Box::new(FakeClipboard::default()),
        system: Box::new(FakeSystem::default()),
        setup: Box::new(NoSetup),
        local_api: Arc::new(Daemon(HOST_STATUS)),
        network: Arc::new(Simulated(pair.host.clone())),
        clock: clock.clone(),
        paths: Arc::new(DirPaths::new(root)),
        secrets: Arc::new(MemorySecretStore::default()),
        downloads: None,
        device_name: "Mac mini".to_owned(),
        device_os: wire::Os::Macos,
        backend: Backend::Macos,
        unsupported: None,
        app_version: "1.0.0".to_owned(),
    }
}

fn viewer_platform(
    pair: &SimPair,
    presenters: &FakePresenterFactory,
    root: &Path,
    host: Option<Box<dyn HostConnector>>,
) -> Platform {
    Platform {
        device: Device {
            name: "MacBook Air".to_owned(),
            os: wire::Os::Macos,
            app_version: "1.0.0".to_owned(),
            decode_caps: FakeStream::default().caps(),
            screen: wire::Screen {
                logical_size: Some(wire::Size {
                    width: 1440,
                    height: 900,
                }),
                scale_milli: 2_000,
                refresh_millihz: 60_000,
            },
        },
        language: Language::En,
        presenters: Arc::new(presenters.clone()),
        audio: None,
        clipboard: None,
        local_api: Some(Arc::new(Daemon(VIEWER_STATUS))),
        network: Arc::new(Simulated(pair.viewer.clone())),
        clock: tokio_clock(VIEWER_CLOCK_START_US),
        wall_clock: WallClock::new(|| WALL_CLOCK_US),
        paths: Arc::new(DirPaths::new(root)),
        secrets: Arc::new(MemorySecretStore::default()),
        biometric: None,
        host,
        survey: None,
    }
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    timeout(WAIT, future).await.expect("it happened in time")
}

async fn ready(runtime: &Runtime) {
    let mut updates = runtime.subscribe();
    let mut status = runtime.status();
    while status.readiness != i32::from(Readiness::Ready) {
        status = within(updates.next()).await.expect("status updates");
    }
}

fn start(platform: Platform) -> (Core, UnboundedReceiver<ui::FromCore>) {
    let (sender, messages) = unbounded_channel();
    let core = Core::new(platform, move |message| {
        let _ = sender.send(message);
    })
    .unwrap();
    (core, messages)
}

async fn state_until(
    messages: &mut UnboundedReceiver<ui::FromCore>,
    wanted: impl Fn(&ui::AppState) -> bool,
) -> ui::AppState {
    within(async {
        loop {
            if let Some(ui::from_core::Message::State(state)) =
                messages.recv().await.expect("the core is running").message
                && wanted(&state)
            {
                return state;
            }
        }
    })
    .await
}

fn send(core: &Core, value: ui::intent::Intent) {
    core.send(ui::Intent { intent: Some(value) });
}

fn streaming(session: &ui::SessionView) -> bool {
    matches!(
        session.phase.as_ref().and_then(|phase| phase.phase.as_ref()),
        Some(ui::session_phase::Phase::Streaming(()))
    )
}

fn surface() -> Surface {
    Surface {
        handle: 1,
        size: Size::new(1280, 720),
        scale_milli: 1_000,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_core_finds_a_host_on_the_tailnet_connects_and_frames_reach_the_presenter() {
    let pair = SimPair::new(5, PathProfile::IDEAL);
    let stream = FakeStream::default();
    let host_clock = tokio_clock(HOST_CLOCK_START_US);
    let host_root = tempfile::tempdir().unwrap();
    let host = Runtime::start(host_platform(&pair, &stream, &host_clock, host_root.path())).unwrap();
    assert_eq!(host.request(Request::SetEnabled(true)).await, Reply::Done);
    ready(&host).await;

    let viewer_root = tempfile::tempdir().unwrap();
    let presenters = FakePresenterFactory::default();
    let (core, mut messages) = start(viewer_platform(&pair, &presenters, viewer_root.path(), None));
    let first = state_until(&mut messages, |_| true).await;
    assert_eq!(first.sessions, []);
    send(
        &core,
        ui::intent::Intent::Visibility(ui::Visibility {
            home_visible: true,
            app_active: true,
        }),
    );
    let found = state_until(&mut messages, |state| {
        state
            .machines
            .iter()
            .any(|machine| machine.id == HOST_NODE && machine.primary_action.is_some())
    })
    .await;
    assert_eq!(found.tailnet, i32::from(ui::TailnetStatus::Ready));
    assert_eq!(found.machines[0].name, "Mac mini");

    send(&core, ui::intent::Intent::Connect(HOST_NODE.to_owned()));
    let opened = state_until(&mut messages, |state| !state.sessions.is_empty()).await;
    let session = opened.sessions[0].id;
    assert_eq!(
        core.attach_surface(session + 1_000, surface()),
        Err(SurfaceError::UnknownSession)
    );
    core.attach_surface(session, surface()).unwrap();
    let live = state_until(&mut messages, |state| state.sessions.iter().any(streaming)).await;
    assert_eq!(live.sessions[0].machine, HOST_NODE);
    let tools = live.sessions[0].tools.clone().unwrap_or_default();
    assert!(tools.keyboard && !tools.view_only);
    assert_eq!(live.sessions[0].title, "Mac mini");
    assert_eq!(live.sessions[0].capture(), ui::InputCapture::Window);
    let close = live.sessions[0].close.clone().unwrap_or_default();
    assert_eq!(close.intent, Some(ui::intent::Intent::Disconnect(session)));

    let presenter = presenters.presenters().remove(0);
    stream.tick(host_clock.now_us());
    within(async {
        while presenter.frames().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(presenter.frames()[0].keyframe);

    core.resize_surface(session, Size::new(1600, 900), 2_000);
    core.detach_surface(session);
    core.send(close);
    let closed = state_until(&mut messages, |state| {
        state.sessions.iter().all(|view| view.id != session)
    })
    .await;
    assert!(closed.machines.iter().all(|machine| machine.ending.is_none()));
    core.shutdown();
    host.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_offline_computer_is_worded_from_when_tailscale_last_saw_it_by_the_platform_wall_clock() {
    let pair = SimPair::new(11, PathProfile::IDEAL);
    let root = tempfile::tempdir().unwrap();
    let mut hosts = KnownHosts::default();
    let mut mini = HostRecord::new(HOST_NODE);
    mini.name = "Mac mini".to_owned();
    mini.os = wire::Os::Macos.into();
    hosts.remember(mini);
    openremote_store::save(&KnownHosts::path(&DirPaths::new(root.path())), &hosts).unwrap();
    let platform = Platform {
        local_api: Some(Arc::new(Daemon(OFFLINE_STATUS))),
        ..viewer_platform(&pair, &FakePresenterFactory::default(), root.path(), None)
    };
    let (core, mut messages) = start(platform);
    send(
        &core,
        ui::intent::Intent::Visibility(ui::Visibility {
            home_visible: true,
            app_active: true,
        }),
    );
    let worded = state_until(&mut messages, |state| {
        state.machines.iter().any(|machine| {
            machine
                .card
                .as_ref()
                .is_some_and(|card| card.status.starts_with("Turned off"))
        })
    })
    .await;
    assert_eq!(
        worded.machines[0].card.as_ref().map(|card| card.status.as_str()),
        Some("Turned off 3 hours ago")
    );
    core.shutdown();
}

#[cfg(feature = "in-process-host")]
mod in_process {
    use openremote_app::{HostConnection, HostControlError, InProcessHost};
    use openremote_proto::ipc::{Done, SetEnabled, Subscribe, app_message, hostd_message};

    use super::*;

    #[tokio::test]
    async fn an_in_process_host_starts_once_reports_its_status_and_answers_requests() {
        let pair = SimPair::new(9, PathProfile::IDEAL);
        let root = tempfile::tempdir().unwrap();
        let clock = tokio_clock(HOST_CLOCK_START_US);
        let host = InProcessHost::new(host_platform(&pair, &FakeStream::default(), &clock, root.path()));
        let HostConnection {
            control,
            mut statuses,
        } = within(host.connect()).await.unwrap();
        let mut first = within(statuses.recv()).await.unwrap();
        while first.backend != i32::from(Backend::Macos) {
            first = within(statuses.recv()).await.unwrap();
        }
        assert!(!first.enabled);
        let reply = within(control.request(app_message::Msg::SetEnabled(SetEnabled { enabled: true }))).await;
        assert_eq!(reply.unwrap(), hostd_message::Msg::Done(Done {}));
        while !within(statuses.recv()).await.unwrap().enabled {}
        assert!(matches!(
            within(host.connect()).await,
            Err(HostControlError::AlreadyStarted)
        ));
        within(control.shutdown()).await;
        assert!(matches!(
            within(control.request(app_message::Msg::Subscribe(Subscribe {}))).await,
            Err(HostControlError::Stopped)
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_core_runs_an_in_process_host_and_answering_yes_turns_hosting_on() {
        let pair = SimPair::new(10, PathProfile::IDEAL);
        let host_root = tempfile::tempdir().unwrap();
        let viewer_root = tempfile::tempdir().unwrap();
        let clock = tokio_clock(HOST_CLOCK_START_US);
        let host = InProcessHost::new(host_platform(
            &pair,
            &FakeStream::default(),
            &clock,
            host_root.path(),
        ));
        let presenters = FakePresenterFactory::default();
        let (core, mut messages) = start(viewer_platform(
            &pair,
            &presenters,
            viewer_root.path(),
            Some(Box::new(host)),
        ));
        let asked = state_until(&mut messages, |state| {
            state
                .host
                .as_ref()
                .is_some_and(|host| host.backend == i32::from(Backend::Macos))
        })
        .await;
        assert!(asked.setup.unwrap().ask_hosting);
        send(&core, ui::intent::Intent::AnswerHostQuestion(true));
        let on = state_until(&mut messages, |state| {
            state.host.as_ref().is_some_and(|host| host.enabled)
        })
        .await;
        assert!(!on.setup.unwrap().ask_hosting);
        assert_eq!(on.problem, None);
        drop(core);
    }
}
