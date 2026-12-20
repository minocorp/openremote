mod admission;
mod displays;
mod lifecycle;
mod status;
mod uploads;

use std::net::SocketAddr;
use std::path::PathBuf;

use openremote_auth::{ApprovedDevices, Fingerprint, Peer, UserId};
use openremote_media::{
    ColorSpace, DisplayInfo, HostCondition, PermissionKind, Point, Size, StreamParams, StreamRequest,
    SystemState,
};
use openremote_proto::ipc::Backend;
use openremote_proto::wire::{
    self, ClientMessage, Configure, Feature, Hello, Os, Purpose, Screen, ServerMessage, Start,
    client_message, server_message,
};
use openremote_testkit::{FakeClock, Harness};
use serde_json::json;

use super::{ConnId, Device, HostCommand, HostMachine, HostSetup, HostSignal, SelfNode, StreamOp};
use crate::config::HostConfig;
use crate::testing::caps;

pub(super) const START_US: u64 = 1_000_000;
pub(super) const DOWNLOADS: &str = "/downloads";

pub(super) fn alice() -> Peer {
    Peer {
        user: UserId(1),
        login_name: "alice@example.com".to_owned(),
        display_name: "Alice".to_owned(),
        ..Peer::default()
    }
}

pub(super) fn bob() -> Peer {
    Peer {
        user: UserId(2),
        login_name: "bob@example.com".to_owned(),
        display_name: "Bob".to_owned(),
        grants: vec![json!({"role": "control"})],
        ..Peer::default()
    }
}

pub(super) fn carol() -> Peer {
    Peer {
        user: UserId(3),
        login_name: "carol@example.com".to_owned(),
        display_name: "Carol".to_owned(),
        grants: vec![json!({"role": "view"})],
        ..Peer::default()
    }
}

pub(super) fn stranger() -> Peer {
    Peer {
        user: UserId(9),
        login_name: "mallory@example.com".to_owned(),
        ..Peer::default()
    }
}

pub(super) fn built_in() -> DisplayInfo {
    DisplayInfo {
        id: 1,
        name: "Built-in Display".to_owned(),
        pixel_size: Size::new(2_560, 1_600),
        logical_size: Size::new(1_280, 800),
        scale_milli: 2_000,
        refresh_millihz: 60_000,
        origin: Point { x: 0, y: 0 },
        is_primary: true,
        is_virtual: false,
    }
}

pub(super) fn external() -> DisplayInfo {
    DisplayInfo {
        id: 2,
        name: "Studio Display".to_owned(),
        pixel_size: Size::new(3_840, 2_160),
        logical_size: Size::new(1_920, 1_080),
        origin: Point { x: 1_280, y: 0 },
        is_primary: false,
        ..built_in()
    }
}

pub(super) fn setup() -> HostSetup {
    HostSetup {
        device: Device {
            name: "Mac mini".to_owned(),
            os: Os::Macos,
            app_version: "1.0.0".to_owned(),
        },
        backend: Backend::Macos,
        unsupported: None,
        caps: caps(),
        host_key: Fingerprint([0xab; 32]),
        downloads: Some(PathBuf::from(DOWNLOADS)),
        config: HostConfig {
            enabled: true,
            lock_on_end: true,
            ..HostConfig::default()
        },
        approved: ApprovedDevices::default(),
        system: SystemState::default(),
        displays: vec![built_in(), external()],
        seed: [5; 32],
        min_viewer_minor: 0,
    }
}

pub(super) fn self_node() -> SelfNode {
    SelfNode {
        id: "nHOST1".to_owned(),
        peer: alice(),
        addresses: vec!["100.64.0.2".parse().unwrap()],
    }
}

pub(super) fn missing_input() -> SystemState {
    SystemState {
        conditions: Vec::new(),
        missing_permissions: vec![PermissionKind::Input],
        secure_desktop: false,
    }
}

pub(super) fn condition(condition: HostCondition) -> SystemState {
    SystemState {
        conditions: vec![condition],
        ..SystemState::default()
    }
}

pub(super) fn hello(purpose: Purpose) -> Hello {
    Hello {
        protocol_minor: 0,
        app_version: "1.0.0".to_owned(),
        device_name: "iPad".to_owned(),
        device_os: Os::Ipados.into(),
        purpose: purpose.into(),
        decode_caps: Some(wire::CodecCaps::from_decoders(&caps())),
        viewer_screen: Some(Screen {
            logical_size: Some(wire::Size {
                width: 1_180,
                height: 820,
            }),
            scale_milli: 2_000,
            refresh_millihz: 120_000,
        }),
        features: [Feature::Audio, Feature::Fec, Feature::ClipboardRich]
            .into_iter()
            .map(i32::from)
            .collect(),
        ..Hello::default()
    }
}

pub(super) fn message(msg: client_message::Msg) -> ClientMessage {
    ClientMessage { msg: Some(msg) }
}

pub(super) fn remote(conn: u64) -> SocketAddr {
    SocketAddr::new(
        std::net::IpAddr::V4(std::net::Ipv4Addr::new(100, 64, 1, u8::try_from(conn).unwrap())),
        50_000,
    )
}

pub(super) fn device(conn: u64) -> Fingerprint {
    Fingerprint([u8::try_from(conn).unwrap(); 32])
}

pub(super) struct Host {
    pub(super) harness: Harness<HostMachine>,
}

impl Host {
    pub(super) fn new() -> Self {
        Self::with(setup())
    }

    pub(super) fn with(setup: HostSetup) -> Self {
        let mut harness = Harness::new(HostMachine::new(setup), FakeClock::starting_at(START_US), |_| {
            HostSignal::Tick
        });
        harness.feed(HostSignal::TailnetUp(self_node()));
        Self { harness }
    }

    pub(super) fn feed(&mut self, signal: HostSignal) -> Vec<HostCommand> {
        self.harness.feed(signal)
    }

    pub(super) fn advance_us(&mut self, by_us: u64) -> Vec<HostCommand> {
        self.harness
            .advance(std::time::Duration::from_micros(by_us))
            .into_iter()
            .map(|(_, command)| command)
            .collect()
    }

    pub(super) fn connect_as(
        &mut self,
        conn: u64,
        device: Fingerprint,
        peer: Option<Peer>,
    ) -> Vec<HostCommand> {
        let mut out = self.feed(HostSignal::Accepted {
            conn: ConnId(conn),
            remote: remote(conn),
            device,
            exporter: [u8::try_from(conn).unwrap(); 32],
        });
        out.extend(self.feed(HostSignal::WhoIs {
            conn: ConnId(conn),
            peer,
        }));
        out
    }

    pub(super) fn connect(&mut self, conn: u64, peer: Option<Peer>) -> Vec<HostCommand> {
        self.connect_as(conn, device(conn), peer)
    }

    pub(super) fn client(&mut self, conn: u64, msg: client_message::Msg) -> Vec<HostCommand> {
        self.feed(HostSignal::Client {
            conn: ConnId(conn),
            message: message(msg),
        })
    }

    pub(super) fn hello(&mut self, conn: u64, hello: Hello) -> Vec<HostCommand> {
        self.client(conn, client_message::Msg::Hello(hello))
    }

    pub(super) fn start(&mut self, conn: u64, start: Start) -> Vec<HostCommand> {
        self.client(conn, client_message::Msg::Start(start))
    }

    pub(super) fn started(&mut self, out: &[HostCommand]) -> Vec<HostCommand> {
        let request = request(out).expect("a stream start");
        self.feed(HostSignal::StreamStarted {
            epoch: request.epoch,
            result: Ok(params(&request)),
        })
    }

    pub(super) fn session_with(&mut self, conn: u64, peer: Peer, configure: Configure) -> Vec<HostCommand> {
        self.connect(conn, Some(peer));
        self.hello(conn, hello(Purpose::Session));
        let mut out = self.start(
            conn,
            Start {
                configure: Some(configure),
                ..Start::default()
            },
        );
        let started = self.started(&out);
        out.extend(started);
        out
    }

    pub(super) fn session(&mut self, conn: u64) -> Vec<HostCommand> {
        self.session_with(conn, alice(), Configure::default())
    }
}

pub(super) fn params(request: &StreamRequest) -> StreamParams {
    StreamParams {
        codec: request.codec,
        chroma: request.chroma,
        bit_depth: request.bit_depth,
        pixel_size: request.pixel_size,
        fps: request.fps,
        color: ColorSpace::Srgb,
        ltr: request.ltr,
    }
}

pub(super) fn request(out: &[HostCommand]) -> Option<StreamRequest> {
    out.iter().rev().find_map(|command| match command {
        HostCommand::Stream(StreamOp::Start(request)) => Some(*request),
        _ => None,
    })
}

pub(super) fn sent(out: &[HostCommand], conn: u64) -> Vec<server_message::Msg> {
    out.iter()
        .filter_map(|command| match command {
            HostCommand::Send {
                conn: to,
                message: ServerMessage { msg: Some(msg) },
            } if *to == ConnId(conn) => Some(msg.clone()),
            _ => None,
        })
        .collect()
}

pub(super) fn closes(out: &[HostCommand], conn: u64) -> bool {
    out.contains(&HostCommand::Close(ConnId(conn)))
}

pub(super) fn welcome(out: &[HostCommand], conn: u64) -> wire::Welcome {
    sent(out, conn)
        .into_iter()
        .find_map(|msg| match msg {
            server_message::Msg::Welcome(welcome) => Some(welcome),
            _ => None,
        })
        .expect("a welcome")
}

pub(super) fn session_started(out: &[HostCommand], conn: u64) -> wire::SessionStarted {
    sent(out, conn)
        .into_iter()
        .find_map(|msg| match msg {
            server_message::Msg::SessionStarted(started) => Some(started),
            _ => None,
        })
        .expect("a session start")
}

pub(super) fn ended(out: &[HostCommand], conn: u64) -> Option<wire::Ended> {
    sent(out, conn).into_iter().find_map(|msg| match msg {
        server_message::Msg::Ended(ended) => Some(ended),
        _ => None,
    })
}

pub(super) fn refused(out: &[HostCommand], conn: u64) -> Option<wire::StartRefused> {
    sent(out, conn).into_iter().find_map(|msg| match msg {
        server_message::Msg::StartRefused(refused) => Some(refused),
        _ => None,
    })
}
