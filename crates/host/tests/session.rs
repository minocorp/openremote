#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use openremote_auth::generate_tls_identity;
use openremote_host::{HostPlatform, Network, Reply, Request, Runtime, SetupSteps};
use openremote_media::{CallError, Clock, StreamBackend};
use openremote_proto::datagram::{FrameFlags, HostDatagram, HostPayload, VideoFragment};
use openremote_proto::ipc::{Backend, Readiness, SetupStep};
use openremote_proto::wire::{
    self, ClientMessage, Hello, Os, Purpose, ServerMessage, SessionStarted, Start, StreamStarted, Welcome,
    client_message, server_message,
};
use openremote_store::testing::{DirPaths, MemorySecretStore};
use openremote_tailnet::{ConnectFuture, LocalApiConnection, LocalApiConnector};
use openremote_testkit::{
    FakeAudio, FakeClipboard, FakeDisplays, FakeInput, FakeStream, FakeSystem, PathProfile, SimPair,
    SimSocket, tokio_clock,
};
use openremote_transport::{
    Alpn, Channel, Identity, MessageReceiver, MessageSender, PinCheck, client_config, connect,
    endpoint_config, open_bi,
};
use quinn::{AsyncUdpSocket, Connection, Endpoint, TokioRuntime};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(10);
const HOST_CLOCK_START_US: u64 = 7_000_000_000;
const CAPTURED_AGO_US: u64 = 5_000;
const STATUS: &str = r#"{"BackendState":"Running","Self":{"ID":"nMACMINI1","HostName":"Mac mini","OS":"macOS","UserID":1001,"TailscaleIPs":["100.64.0.2"],"Online":true},"Peer":{},"User":{"1001":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"}}}"#;
const WHOIS: &str = r#"{"Node":{"StableID":"nIPAD1","User":1001},"UserProfile":{"ID":1001,"LoginName":"alice@example.com","DisplayName":"Alice"},"CapMap":null}"#;
const RUNNING: &str = "{\"State\":6}\n";

struct Daemon;

impl LocalApiConnector for Daemon {
    fn connect(&self) -> ConnectFuture<'_> {
        Box::pin(async {
            let (client, server) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve(server));
            Ok(LocalApiConnection {
                stream: Box::new(client),
                token: None,
            })
        })
    }
}

async fn serve(mut io: DuplexStream) -> io::Result<()> {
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
        STATUS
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
        Some([1; 32])
    }
}

struct NoSetup;

impl SetupSteps for NoSetup {
    fn run(&mut self, _: SetupStep) -> Result<(), CallError> {
        Ok(())
    }
}

fn platform(pair: &SimPair, stream: &FakeStream, clock: &Clock, root: &Path) -> HostPlatform {
    HostPlatform {
        stream: Box::new(stream.clone()),
        input: Box::new(FakeInput::default()),
        displays: Box::new(FakeDisplays::default()),
        audio: Box::new(FakeAudio::default()),
        clipboard: Box::new(FakeClipboard::default()),
        system: Box::new(FakeSystem::default()),
        setup: Box::new(NoSetup),
        local_api: Arc::new(Daemon),
        network: Arc::new(Simulated(pair.host.clone())),
        clock: clock.clone(),
        paths: Arc::new(DirPaths::new(root)),
        secrets: Arc::new(MemorySecretStore::default()),
        downloads: None,
        device_name: "Mac mini".to_owned(),
        device_os: Os::Macos,
        backend: Backend::Macos,
        unsupported: None,
        app_version: "1.0.0".to_owned(),
    }
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    timeout(WAIT, future).await.expect("the host answered in time")
}

async fn ready(runtime: &Runtime) {
    let mut updates = runtime.subscribe();
    let mut status = runtime.status();
    while status.readiness != i32::from(Readiness::Ready) {
        status = within(updates.next()).await.expect("status updates");
    }
}

fn hello(resume_token: Vec<u8>) -> Hello {
    Hello {
        app_version: "1.0.0".to_owned(),
        device_name: "iPad".to_owned(),
        device_os: Os::Ipados.into(),
        purpose: Purpose::Session.into(),
        decode_caps: Some(wire::CodecCaps::from_decoders(&FakeStream::default().caps())),
        resume_token: resume_token.into(),
        ..Hello::default()
    }
}

struct Viewer {
    connection: Connection,
    control: MessageSender,
    replies: MessageReceiver,
}

impl Viewer {
    async fn connect(endpoint: &Endpoint, identity: &Identity, host: SocketAddr) -> Self {
        let pin: Arc<dyn PinCheck> = Arc::new(|_: &[u8]| true);
        let config = client_config(identity, pin, Alpn::CURRENT, 10_000_000).unwrap();
        let connection = within(connect(endpoint, config, host)).await.unwrap();
        let (control, replies) = within(open_bi(&connection, Channel::Control)).await.unwrap();
        Self {
            connection,
            control,
            replies,
        }
    }

    async fn send(&mut self, msg: client_message::Msg) {
        self.control
            .send(&ClientMessage { msg: Some(msg) })
            .await
            .unwrap();
    }

    async fn next(&mut self) -> server_message::Msg {
        within(self.replies.next::<ServerMessage>())
            .await
            .unwrap()
            .and_then(|message| message.msg)
            .expect("a server message")
    }

    async fn welcome(&mut self) -> Welcome {
        match self.next().await {
            server_message::Msg::Welcome(welcome) => welcome,
            other => panic!("expected Welcome, got {other:?}"),
        }
    }

    async fn session_started(&mut self) -> SessionStarted {
        match self.next().await {
            server_message::Msg::SessionStarted(started) => started,
            other => panic!("expected SessionStarted, got {other:?}"),
        }
    }

    async fn stream_started(&mut self) -> StreamStarted {
        match self.next().await {
            server_message::Msg::StreamStarted(started) => started,
            other => panic!("expected StreamStarted, got {other:?}"),
        }
    }

    async fn keyframe(&self, epoch: u32) -> VideoFragment {
        loop {
            let bytes = within(self.connection.read_datagram()).await.unwrap();
            if let Ok(HostDatagram {
                payload: HostPayload::Video(fragment),
                ..
            }) = HostDatagram::parse(bytes)
                && u32::from(fragment.header.epoch) == epoch
                && fragment.header.flags.contains(FrameFlags::KEYFRAME)
                && fragment.header.frag == 0
            {
                return fragment;
            }
        }
    }
}

struct Streaming {
    runtime: Runtime,
    viewer: Viewer,
    session: SessionStarted,
    started: StreamStarted,
    endpoint: Endpoint,
    identity: Identity,
}

async fn streaming(pair: &SimPair, stream: &FakeStream, clock: &Clock, root: &Path) -> Streaming {
    let runtime = Runtime::start(platform(pair, stream, clock, root)).unwrap();
    assert_eq!(runtime.request(Request::SetEnabled(true)).await, Reply::Done);
    ready(&runtime).await;
    let certificate = generate_tls_identity(SystemTime::now()).unwrap();
    let identity = Identity::new(certificate.certificate_der, certificate.private_key_der);
    let endpoint = Endpoint::new_with_abstract_socket(
        endpoint_config(Some([2; 32])),
        None,
        pair.viewer.clone(),
        Arc::new(TokioRuntime),
    )
    .unwrap();
    let mut viewer = Viewer::connect(&endpoint, &identity, pair.host.addr()).await;
    viewer.send(client_message::Msg::Hello(hello(Vec::new()))).await;
    let welcome = viewer.welcome().await;
    assert_eq!(welcome.host_name, "Mac mini");
    assert!(!welcome.resumed);
    viewer.send(client_message::Msg::Start(Start::default())).await;
    let session = viewer.session_started().await;
    assert_eq!(session.role, i32::from(wire::Role::Control));
    let started = viewer.stream_started().await;
    Streaming {
        runtime,
        viewer,
        session,
        started,
        endpoint,
        identity,
    }
}

#[tokio::test]
async fn a_viewer_starts_a_session_receives_a_keyframe_and_resumes_after_losing_the_connection() {
    let pair = SimPair::new(7, PathProfile::IDEAL);
    let stream = FakeStream::default();
    let clock = tokio_clock(HOST_CLOCK_START_US);
    let root = tempfile::tempdir().unwrap();
    let Streaming {
        runtime,
        viewer: first,
        session,
        started,
        endpoint,
        identity,
    } = streaming(&pair, &stream, &clock, root.path()).await;
    stream.tick(clock.now_us());
    assert!(first.keyframe(started.epoch).await.header.count > 1);

    first.connection.close(0_u32.into(), b"network lost");
    let mut second = Viewer::connect(&endpoint, &identity, pair.host.addr()).await;
    second
        .send(client_message::Msg::Hello(hello(session.resume_token.to_vec())))
        .await;
    assert!(second.welcome().await.resumed);
    let resumed = second.session_started().await;
    assert_eq!(resumed.session_id, session.session_id);
    assert_ne!(resumed.resume_token, session.resume_token);
    let restarted = second.stream_started().await;
    assert!(restarted.epoch > started.epoch);
    stream.tick(clock.now_us());
    assert!(second.keyframe(restarted.epoch).await.header.count > 1);

    runtime.shutdown().await;
}

#[tokio::test]
async fn the_host_time_of_a_frame_is_measured_on_the_clock_the_platform_stamps_captures_with() {
    let pair = SimPair::new(8, PathProfile::IDEAL);
    let stream = FakeStream::default();
    let clock = tokio_clock(HOST_CLOCK_START_US);
    let root = tempfile::tempdir().unwrap();
    let live = streaming(&pair, &stream, &clock, root.path()).await;
    let captured_us = clock.now_us() - CAPTURED_AGO_US;
    stream.tick(captured_us);
    let timing = live
        .viewer
        .keyframe(live.started.epoch)
        .await
        .timing
        .expect("the first fragment carries the frame timing");
    let waited_at_most_us = CAPTURED_AGO_US + u64::try_from(WAIT.as_micros()).unwrap();
    assert_eq!(timing.capture_us, captured_us);
    assert!(
        (CAPTURED_AGO_US..waited_at_most_us).contains(&u64::from(timing.host_us)),
        "host time {} us",
        timing.host_us
    );
    live.runtime.shutdown().await;
}
