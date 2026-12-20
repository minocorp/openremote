#![allow(clippy::unwrap_used)]

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use openremote_auth::generate_tls_identity;
use openremote_media::{CodecCaps, Size, Surface};
use openremote_proto::StateMachine;
use openremote_proto::datagram::{FrameFlags, ViewerDatagram};
use openremote_proto::wire::{self, client_message, server_message};
use openremote_store::testing::DirPaths;
use openremote_testkit::{
    FakePresenter, FakePresenterFactory, FrameStamp, PathProfile, SimPair, tokio_clock,
};
use openremote_transport::{
    Identity, MessageReceiver, MessageSender, OutgoingFrame, Pacer, PacerAction, PacerConfig, PacerEvent,
    accept_bi, endpoint_config, handshake, server_config, server_tls,
};
use openremote_viewer::{
    Command, Connector, HostRecord, IdentitySource, Phase, ProbeOutcome, Prober, SessionConfig, SessionDeps,
    SessionHandle, StatsSample, Update, ViewerInfo, WatchHandle, WatchUpdate,
};
use quinn::{Connection, Endpoint, TokioRuntime};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

const NODE: &str = "nFakeHost1CNTRL";
const FRAME_US: u64 = 16_667;
const TOKEN: [u8; 32] = [7; 32];
const STEP: Duration = Duration::from_millis(1);
const YIELDS_PER_STEP: usize = 8;
const PATIENCE: Duration = Duration::from_secs(60);
const VIEWER_CLOCK_START_US: u64 = 9_000_000_000;

fn identity() -> Identity {
    let tls = generate_tls_identity(SystemTime::now()).unwrap();
    Identity::new(tls.certificate_der, tls.private_key_der)
}

struct Net {
    sim: SimPair,
    host: Endpoint,
    viewer: Endpoint,
}

fn net(seed: u64, path: PathProfile) -> Net {
    let sim = SimPair::new(seed, path);
    let runtime = Arc::new(TokioRuntime);
    let server = server_config(&server_tls(&identity()).unwrap(), 50_000_000);
    let host = Endpoint::new_with_abstract_socket(
        endpoint_config(Some([1; 32])),
        Some(server),
        sim.host.clone(),
        runtime.clone(),
    )
    .unwrap();
    let viewer =
        Endpoint::new_with_abstract_socket(endpoint_config(Some([2; 32])), None, sim.viewer.clone(), runtime)
            .unwrap();
    Net { sim, host, viewer }
}

fn viewer_info() -> ViewerInfo {
    ViewerInfo {
        app_version: "1.0.0".into(),
        device_name: "MacBook Air".into(),
        os: wire::Os::Macos,
        decode_caps: CodecCaps::default(),
        screen: wire::Screen {
            logical_size: Some(wire::Size {
                width: 1440,
                height: 900,
            }),
            scale_milli: 2_000,
            refresh_millihz: 60_000,
        },
        audio: false,
        biometric_public_key: None,
    }
}

fn start_session(net: &Net, factory: &FakePresenterFactory) -> (SessionHandle, UnboundedReceiver<Update>) {
    let config = SessionConfig {
        record: HostRecord::new(NODE),
        identity: IdentitySource::LocalApi,
        viewer: viewer_info(),
    };
    let deps = SessionDeps {
        connector: Connector::new(net.viewer.clone(), identity()),
        address: net.sim.host.addr(),
        biometric: None,
        clipboard: None,
        audio: None,
        clock: tokio_clock(VIEWER_CLOCK_START_US),
        paths: Arc::new(DirPaths::new(std::path::Path::new("/fake/viewer"))),
    };
    let (handle, updates) = SessionHandle::spawn(config, deps).unwrap();
    let surface = Surface {
        handle: 1,
        size: Size::new(1280, 720),
        scale_milli: 1_000,
    };
    handle.attach_surface(factory, surface, 60_000).unwrap();
    handle.command(Command::Start { view_only: false }).unwrap();
    (handle, updates)
}

async fn accept(endpoint: &Endpoint) -> Connection {
    let incoming = endpoint.accept().await.unwrap();
    handshake(incoming.accept().unwrap()).await.unwrap()
}

async fn reply(control: &mut MessageSender, message: server_message::Msg) {
    control
        .send(&wire::ServerMessage { msg: Some(message) })
        .await
        .unwrap();
}

async fn next_message(requests: &mut MessageReceiver) -> client_message::Msg {
    requests
        .next::<wire::ClientMessage>()
        .await
        .unwrap()
        .unwrap()
        .msg
        .unwrap()
}

async fn greet(connection: &Connection) -> (MessageSender, MessageReceiver, wire::Hello) {
    let (_, control, mut requests) = accept_bi(connection).await.unwrap();
    let client_message::Msg::Hello(hello) = next_message(&mut requests).await else {
        panic!("the viewer must open with Hello");
    };
    (control, requests, hello)
}

fn welcome(resumed: bool) -> wire::Welcome {
    wire::Welcome {
        host_name: "Mac mini".into(),
        host_os: wire::Os::Macos as i32,
        stable_node_id: NODE.into(),
        role: wire::Role::Control as i32,
        resumed,
        ..wire::Welcome::default()
    }
}

async fn open_session(connection: &Connection, epoch: u32) -> (wire::Hello, MessageSender) {
    let (mut control, mut requests, hello) = greet(connection).await;
    let resumed = hello.resume_token.as_ref() == TOKEN;
    reply(&mut control, server_message::Msg::Welcome(welcome(resumed))).await;
    if !resumed {
        assert!(matches!(
            next_message(&mut requests).await,
            client_message::Msg::Start(_)
        ));
    }
    let started = wire::SessionStarted {
        session_id: Bytes::from_static(b"session-1"),
        resume_token: Bytes::copy_from_slice(&TOKEN),
        role: wire::Role::Control as i32,
    };
    reply(&mut control, server_message::Msg::SessionStarted(started)).await;
    let stream = wire::StreamStarted {
        epoch,
        display_id: 1,
        codec: wire::Codec::Hevc as i32,
        chroma: wire::Chroma::Chroma420 as i32,
        bit_depth: 8,
        pixel_size: Some(wire::Size {
            width: 1280,
            height: 720,
        }),
        max_fps: 60,
        ..wire::StreamStarted::default()
    };
    reply(&mut control, server_message::Msg::StreamStarted(stream)).await;
    tokio::spawn(async move { while let Ok(Some(_)) = requests.next::<wire::ClientMessage>().await {} });
    (hello, control)
}

#[derive(Clone, Copy)]
enum Keyframes {
    Every,
    FirstOnly,
}

async fn stream_frames(
    connection: &Connection,
    epoch: u16,
    frames: Range<u32>,
    keyframes: Keyframes,
    linger: Duration,
) {
    let mut pacer = Pacer::new(PacerConfig {
        max_datagram_size: connection.max_datagram_size().unwrap(),
        target_bps: 20_000_000,
        srtt_us: 30_000,
        fec: false,
    });
    let base = Instant::now();
    let now_us = || u64::try_from(base.elapsed().as_micros()).unwrap();
    let end_us = u64::from(frames.end - frames.start) * FRAME_US + u64::try_from(linger.as_micros()).unwrap();
    let (mut next, mut next_us) = (frames.start, 0);
    let mut actions = Vec::new();
    while now_us() < end_us {
        let now = now_us();
        if next < frames.end && now >= next_us {
            let keyframe = matches!(keyframes, Keyframes::Every) || next == frames.start;
            let stamp = FrameStamp {
                epoch,
                frame: next,
                keyframe,
            };
            let frame = OutgoingFrame {
                epoch,
                frame: next,
                flags: if keyframe {
                    FrameFlags::KEYFRAME
                } else {
                    FrameFlags::NONE
                },
                capture_us: now,
                data: stamp.payload(4_000),
            };
            pacer.handle(now, PacerEvent::Frame(frame), &mut actions);
            next += 1;
            next_us += FRAME_US;
        }
        pacer.handle(
            now,
            PacerEvent::Tick {
                send_buffer_space: 1 << 20,
            },
            &mut actions,
        );
        for action in actions.drain(..) {
            if let PacerAction::Send { datagram, .. } = action {
                let _ = connection.send_datagram(datagram);
            }
        }
        let wake = [
            pacer.next_deadline(),
            (next < frames.end).then_some(next_us),
            Some(end_us),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap();
        tokio::select! {
            datagram = connection.read_datagram() => match datagram.map(ViewerDatagram::parse) {
                Ok(Ok(ViewerDatagram::Nack(nack))) => pacer.handle(now_us(), PacerEvent::Nack(nack), &mut actions),
                Ok(_) => {}
                Err(_) => return,
            },
            () = tokio::time::sleep_until(base + Duration::from_micros(wake)) => {}
        }
    }
}

async fn step() {
    tokio::time::sleep(STEP).await;
    for _ in 0..YIELDS_PER_STEP {
        tokio::task::yield_now().await;
        std::thread::yield_now();
    }
}

async fn phases_until(updates: &mut UnboundedReceiver<Update>, seen: &mut Vec<Phase>, wanted: &Phase) {
    let start = Instant::now();
    loop {
        while let Ok(update) = updates.try_recv() {
            if let Update::Phase(phase) = update {
                seen.push(phase.clone());
                if phase == *wanted {
                    return;
                }
            }
        }
        assert!(
            start.elapsed() < PATIENCE,
            "never reached {wanted:?} after {seen:?}"
        );
        step().await;
    }
}

fn stamps(presenter: &FakePresenter) -> Vec<(u16, u32)> {
    presenter
        .frames()
        .iter()
        .map(|frame| {
            let stamp = FrameStamp::read(&frame.data).unwrap();
            assert_eq!((stamp.epoch, stamp.frame), (frame.epoch, frame.frame));
            (stamp.epoch, stamp.frame)
        })
        .collect()
}

async fn presented_through(presenter: &FakePresenter, last: (u16, u32)) -> Vec<(u16, u32)> {
    let start = Instant::now();
    loop {
        let shown = stamps(presenter);
        if shown.contains(&last) {
            return shown;
        }
        assert!(
            start.elapsed() < PATIENCE,
            "{last:?} never reached the presenter: {shown:?}"
        );
        step().await;
    }
}

fn on_paused_clock<F: Future>(test: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(test)
}

fn lossy() -> PathProfile {
    PathProfile {
        latency_us: 15_000,
        jitter_us: 2_000,
        loss: 0.03,
        ..PathProfile::IDEAL
    }
}

async fn stream_one_session(seed: u64, keyframes: Keyframes) -> (Net, Vec<(u16, u32)>) {
    let net = net(seed, lossy());
    let factory = FakePresenterFactory::default();
    let (_session, mut updates) = start_session(&net, &factory);
    let host_endpoint = net.host.clone();
    let host = tokio::spawn(async move {
        let connection = accept(&host_endpoint).await;
        let (_, control) = open_session(&connection, 1).await;
        stream_frames(&connection, 1, 0..90, keyframes, Duration::from_secs(1)).await;
        (connection, control)
    });
    let mut phases = Vec::new();
    phases_until(&mut updates, &mut phases, &Phase::Streaming).await;
    assert_eq!(phases, [Phase::Starting, Phase::Streaming]);
    let still_open = host.await.unwrap();
    let presenter = factory.presenters().remove(0);
    let shown = presented_through(&presenter, (1, 89)).await;
    drop(still_open);
    (net, shown)
}

#[test]
fn numbered_keyframes_reach_the_presenter_intact_and_in_order_over_a_lossy_path() {
    on_paused_clock(async {
        let (net, shown) = stream_one_session(11, Keyframes::Every).await;
        assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{shown:?}");
        assert!(
            shown.len() >= 60,
            "only {} of 90 frames were shown: {shown:?}",
            shown.len()
        );
        assert!(net.sim.host_to_viewer().lost > 0);
    });
}

#[test]
fn lost_pieces_of_dependent_frames_are_retransmitted_so_every_frame_arrives_in_order() {
    on_paused_clock(async {
        let (net, shown) = stream_one_session(12, Keyframes::FirstOnly).await;
        let expected: Vec<(u16, u32)> = (0..90).map(|frame| (1, frame)).collect();
        assert_eq!(shown, expected);
        assert!(net.sim.host_to_viewer().lost > 0);
    });
}

#[test]
fn a_dropped_connection_resumes_with_the_token_and_the_next_epoch_follows_in_order() {
    on_paused_clock(async {
        let net = net(
            23,
            PathProfile {
                latency_us: 10_000,
                loss: 0.01,
                ..PathProfile::IDEAL
            },
        );
        let factory = FakePresenterFactory::default();
        let (_session, mut updates) = start_session(&net, &factory);
        let host_endpoint = net.host.clone();
        let host = tokio::spawn(async move {
            let first = accept(&host_endpoint).await;
            let (opening, _first_control) = open_session(&first, 1).await;
            stream_frames(&first, 1, 0..30, Keyframes::Every, Duration::from_millis(300)).await;
            first.close(0_u32.into(), b"gone");
            let second = accept(&host_endpoint).await;
            let (resuming, control) = open_session(&second, 2).await;
            stream_frames(&second, 2, 0..30, Keyframes::Every, Duration::from_secs(1)).await;
            (opening, resuming, second, control)
        });
        let mut seen = Vec::new();
        phases_until(&mut updates, &mut seen, &Phase::Streaming).await;
        phases_until(&mut updates, &mut seen, &Phase::Reconnecting).await;
        phases_until(&mut updates, &mut seen, &Phase::Streaming).await;
        assert_eq!(
            seen,
            [
                Phase::Starting,
                Phase::Streaming,
                Phase::Reconnecting,
                Phase::Streaming
            ]
        );
        let presenter = factory.presenters().remove(0);
        let shown = presented_through(&presenter, (2, 29)).await;
        assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{shown:?}");
        assert!(shown.iter().any(|&(epoch, _)| epoch == 1), "{shown:?}");
        let (opening, resuming, _connection, _control) = host.await.unwrap();
        assert!(opening.resume_token.is_empty());
        assert_eq!(resuming.resume_token.as_ref(), TOKEN);
    });
}

#[test]
fn a_probe_finds_the_host_and_a_watch_follows_its_presence_until_home_is_hidden() {
    on_paused_clock(async {
        let net = net(
            31,
            PathProfile {
                latency_us: 5_000,
                ..PathProfile::IDEAL
            },
        );
        let host_endpoint = net.host.clone();
        let host = tokio::spawn(async move {
            let probed = accept(&host_endpoint).await;
            let (mut control, _requests, probe) = greet(&probed).await;
            reply(&mut control, server_message::Msg::Welcome(welcome(false))).await;
            let watched = accept(&host_endpoint).await;
            let (mut control, requests, watch) = greet(&watched).await;
            reply(&mut control, server_message::Msg::Welcome(welcome(false))).await;
            let presence = wire::Presence {
                input_seq: 3,
                ..wire::Presence::default()
            };
            reply(&mut control, server_message::Msg::Presence(presence)).await;
            (probe.purpose, watch.purpose, watched, control, requests)
        });
        let connector = Connector::new(net.viewer.clone(), identity());
        let prober = Prober::new(
            connector.clone(),
            viewer_info(),
            tokio_clock(VIEWER_CLOCK_START_US),
        );
        let outcome = prober.probe(net.sim.host.addr(), None, false).await;
        assert!(
            matches!(&outcome, ProbeOutcome::Found { welcome, directory: None, fingerprint: Some(_) } if welcome.host_name == "Mac mini"),
            "{outcome:?}"
        );
        let (watch, mut updates) = WatchHandle::spawn(
            connector,
            net.sim.host.addr(),
            None,
            viewer_info(),
            tokio_clock(VIEWER_CLOCK_START_US),
        );
        assert!(matches!(updates.recv().await, Some(WatchUpdate::Welcome(_))));
        assert!(matches!(
            updates.recv().await,
            Some(WatchUpdate::Presence(wire::Presence { input_seq: 3, .. }))
        ));
        let (probe, watching, _connection, _control, _requests) = host.await.unwrap();
        assert_eq!(probe, wire::Purpose::Probe as i32);
        assert_eq!(watching, wire::Purpose::Watch as i32);
        let hidden = Instant::now();
        watch.home_hidden();
        assert_eq!(updates.recv().await, Some(WatchUpdate::Closed));
        assert_eq!(hidden.elapsed(), Duration::from_secs(30));
    });
}

#[test]
fn a_watch_asks_for_the_directory_over_its_own_connection() {
    on_paused_clock(async {
        let net = net(
            37,
            PathProfile {
                latency_us: 5_000,
                ..PathProfile::IDEAL
            },
        );
        let listing = wire::Directory {
            entries: vec![wire::DirectoryEntry {
                stable_node_id: "nGamingPC".into(),
                name: "Gaming PC".into(),
                os: wire::Os::Windows as i32,
                addresses: vec!["100.64.0.3".into()],
                online: true,
            }],
        };
        let answer = listing.clone();
        let host_endpoint = net.host.clone();
        let host = tokio::spawn(async move {
            let watched = accept(&host_endpoint).await;
            let (mut control, mut requests, hello) = greet(&watched).await;
            reply(&mut control, server_message::Msg::Welcome(welcome(false))).await;
            let asked = next_message(&mut requests).await;
            reply(&mut control, server_message::Msg::Directory(answer)).await;
            (hello.purpose, asked, watched, control, requests)
        });
        let connector = Connector::new(net.viewer.clone(), identity());
        let (watch, mut updates) = WatchHandle::spawn(
            connector,
            net.sim.host.addr(),
            None,
            viewer_info(),
            tokio_clock(VIEWER_CLOCK_START_US),
        );
        assert!(matches!(updates.recv().await, Some(WatchUpdate::Welcome(_))));
        watch.request_directory();
        assert_eq!(updates.recv().await, Some(WatchUpdate::Directory(Some(listing))));
        let (purpose, asked, _connection, _control, _requests) = host.await.unwrap();
        assert_eq!(purpose, wire::Purpose::Watch as i32);
        assert_eq!(
            asked,
            client_message::Msg::DirectoryRequest(wire::DirectoryRequest::default())
        );
    });
}

#[test]
fn a_probe_of_a_silent_address_gives_up_after_800_ms() {
    on_paused_clock(async {
        let net = net(41, PathProfile::IDEAL);
        let prober = Prober::new(
            Connector::new(net.viewer.clone(), identity()),
            viewer_info(),
            tokio_clock(VIEWER_CLOCK_START_US),
        );
        let started = Instant::now();
        let outcome = prober
            .probe("100.64.0.9:41900".parse().unwrap(), None, false)
            .await;
        assert_eq!(outcome, ProbeOutcome::Unreachable);
        assert_eq!(started.elapsed(), Duration::from_millis(800));
    });
}

async fn first_stats(updates: &mut UnboundedReceiver<Update>) -> StatsSample {
    tokio::time::timeout(PATIENCE, async {
        loop {
            if let Update::Stats(sample) = updates.recv().await.unwrap() {
                return sample;
            }
        }
    })
    .await
    .unwrap()
}

#[test]
fn presented_frames_and_stats_carry_times_from_the_clock_the_session_was_given() {
    on_paused_clock(async {
        let net = net(
            13,
            PathProfile {
                latency_us: 10_000,
                ..PathProfile::IDEAL
            },
        );
        let factory = FakePresenterFactory::default();
        let (_session, mut updates) = start_session(&net, &factory);
        let host_endpoint = net.host.clone();
        let host = tokio::spawn(async move {
            let connection = accept(&host_endpoint).await;
            let (_, control) = open_session(&connection, 1).await;
            stream_frames(
                &connection,
                1,
                0..30,
                Keyframes::Every,
                Duration::from_millis(1_500),
            )
            .await;
            (connection, control)
        });
        let stats = first_stats(&mut updates).await;
        let still_open = host.await.unwrap();
        let ready: Vec<u64> = factory
            .presenters()
            .remove(0)
            .frames()
            .iter()
            .map(|frame| frame.ready_us)
            .collect();
        assert!(
            stats.at_us >= VIEWER_CLOCK_START_US,
            "stats at {} us",
            stats.at_us
        );
        assert!(
            ready.first().is_some_and(|&first| first >= VIEWER_CLOCK_START_US),
            "{ready:?}"
        );
        assert!(ready.iter().all(|&at| at >= VIEWER_CLOCK_START_US), "{ready:?}");
        drop(still_open);
    });
}
