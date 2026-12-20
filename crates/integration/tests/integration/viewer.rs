use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use openremote_auth::{BiometricKey, generate_tls_identity};
use openremote_media::{ClipboardBackend, Clock, CodecCaps, EncodedFrame, Size, StreamBackend, Surface};
use openremote_proto::wire;
use openremote_store::testing::DirPaths;
use openremote_testkit::{
    FakeClipboard, FakePresenter, FakePresenterFactory, FakeStream, FrameStamp, tokio_clock,
};
use openremote_transport::{Identity, endpoint_config};
use openremote_viewer::{
    Command, Connector, HostRecord, IdentitySource, Phase, SessionConfig, SessionDeps, SessionHandle,
    ShellInput, Update, ViewerInfo,
};
use parking_lot::Mutex;
use quinn::{Endpoint, TokioRuntime};
use tokio::time::Instant;

use crate::clock::eventually;
use crate::rig::{Device, HOST_NODE, Rig};

pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
pub(crate) const VIEWER_CLOCK_START_US: u64 = 9_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Shown {
    pub(crate) epoch: u16,
    pub(crate) frame: u32,
    pub(crate) keyframe: bool,
}

pub(crate) struct Options {
    pub(crate) decode: CodecCaps,
    pub(crate) biometric: Option<Arc<dyn BiometricKey>>,
    pub(crate) seed: u8,
    pub(crate) os: wire::Os,
    pub(crate) last_bitrate_bps: u32,
    pub(crate) free_bytes: Option<u64>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            decode: FakeStream::default().caps(),
            biometric: None,
            seed: 2,
            os: wire::Os::Ipados,
            last_bitrate_bps: 0,
            free_bytes: None,
        }
    }
}

pub(crate) struct Viewer {
    pub(crate) handle: SessionHandle,
    pub(crate) clipboard: FakeClipboard,
    pub(crate) clock: Clock,
    factory: FakePresenterFactory,
    log: Arc<Mutex<Vec<(Duration, Update)>>>,
    checked: Mutex<Vec<Shown>>,
}

impl Viewer {
    pub(crate) fn spawn(rig: &Rig, device: Device) -> Self {
        Self::spawn_with(rig, device, Options::default())
    }

    pub(crate) fn spawn_with(rig: &Rig, device: Device, options: Options) -> Self {
        let endpoint = Endpoint::new_with_abstract_socket(
            endpoint_config(Some([options.seed; 32])),
            None,
            rig.socket_for(device),
            Arc::new(TokioRuntime),
        )
        .unwrap();
        let tls = generate_tls_identity(SystemTime::now()).unwrap();
        let clipboard = FakeClipboard::default();
        let clock = tokio_clock(VIEWER_CLOCK_START_US).in_lockstep();
        let mut record = HostRecord::new(HOST_NODE);
        record.last_bitrate_bps = options.last_bitrate_bps;
        let config = SessionConfig {
            record,
            identity: IdentitySource::LocalApi,
            viewer: info(device, options.os, options.decode),
        };
        let deps = SessionDeps {
            connector: Connector::new(endpoint, Identity::new(tls.certificate_der, tls.private_key_der)),
            address: rig.pair.host.addr(),
            biometric: options.biometric,
            clipboard: Some(Box::new(clipboard.clone()) as Box<dyn ClipboardBackend>),
            audio: None,
            clock: clock.clone(),
            paths: Arc::new(DirPaths::new(Path::new("/fake/viewer")).with_free_bytes(options.free_bytes)),
        };
        let (handle, mut updates) = SessionHandle::spawn(config, deps).unwrap();
        let factory = FakePresenterFactory::default();
        let surface = Surface {
            handle: 1,
            size: Size::new(1280, 720),
            scale_milli: 1_000,
        };
        handle.attach_surface(&factory, surface, 60_000).unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&log);
        let base = rig.base;
        tokio::spawn(async move {
            while let Some(update) = updates.recv().await {
                sink.lock().push((base.elapsed(), update));
            }
        });
        Self {
            handle,
            clipboard,
            clock,
            factory,
            log,
            checked: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn start(rig: &Rig, device: Device) -> Self {
        let viewer = Self::spawn(rig, device);
        viewer.command(Command::Start { view_only: false });
        viewer
    }

    pub(crate) fn command(&self, command: Command) {
        self.handle.command(command).unwrap();
    }

    pub(crate) fn input(&self, input: ShellInput) {
        self.handle.input(input).unwrap();
    }

    pub(crate) fn updates(&self) -> Vec<(Duration, Update)> {
        self.log.lock().clone()
    }

    pub(crate) fn phases(&self) -> Vec<Phase> {
        self.log
            .lock()
            .iter()
            .filter_map(|(_, update)| match update {
                Update::Phase(phase) => Some(phase.clone()),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn phase(&self) -> Option<Phase> {
        self.phases().pop()
    }

    pub(crate) async fn reached(&self, phase: &Phase) -> Duration {
        self.reached_within(PATIENCE, phase).await
    }

    pub(crate) async fn reached_within(&self, within: Duration, phase: &Phase) -> Duration {
        let wanted = phase.clone();
        eventually(within, &format!("{phase:?}"), || {
            self.phase().as_ref() == Some(&wanted)
        })
        .await
    }

    pub(crate) fn streams(&self) -> Vec<wire::StreamStarted> {
        self.log
            .lock()
            .iter()
            .filter_map(|(_, update)| match update {
                Update::Stream(started) => Some(*started),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn presenter(&self) -> Option<FakePresenter> {
        self.factory.presenters().into_iter().next()
    }

    pub(crate) fn shown(&self) -> Vec<Shown> {
        let frames = self
            .presenter()
            .map_or_else(Vec::new, |presenter| presenter.frames());
        let mut checked = self.checked.lock();
        let fresh: Vec<Shown> = frames[checked.len()..].iter().map(check).collect();
        checked.extend(fresh);
        checked.clone()
    }

    pub(crate) async fn shows_frames(&self, count: usize) -> Duration {
        eventually(PATIENCE, &format!("{count} frames shown"), || {
            self.shown().len() >= count
        })
        .await
    }
}

fn check(frame: &EncodedFrame) -> Shown {
    let stamp = read_stamp(&frame.data);
    assert_eq!((stamp.epoch, stamp.frame), (frame.epoch, frame.frame));
    Shown {
        epoch: stamp.epoch,
        frame: stamp.frame,
        keyframe: stamp.keyframe,
    }
}

fn read_stamp(data: &[u8]) -> FrameStamp {
    let stamped = data
        .get(11..FrameStamp::HEADER_LEN)
        .and_then(|len| <[u8; 4]>::try_from(len).ok())
        .map_or(data.len(), |len| {
            usize::try_from(u32::from_be_bytes(len)).unwrap()
        });
    let (payload, padding) = data.split_at(stamped.min(data.len()));
    assert!(
        padding.iter().all(|&byte| byte == 0),
        "only FEC zero padding may follow a frame"
    );
    FrameStamp::read(payload).unwrap_or_else(|| panic!("a corrupt frame of {} bytes", data.len()))
}

pub(crate) async fn time_to_first_frame(viewer: &Viewer) -> Duration {
    let started = Instant::now();
    viewer.shows_frames(1).await;
    started.elapsed()
}

fn info(device: Device, os: wire::Os, decode: CodecCaps) -> ViewerInfo {
    ViewerInfo {
        app_version: "1.0.0".into(),
        device_name: device.name.into(),
        os,
        decode_caps: decode,
        screen: wire::Screen {
            logical_size: Some(wire::Size {
                width: 1180,
                height: 820,
            }),
            scale_milli: 2_000,
            refresh_millihz: 60_000,
        },
        audio: false,
        biometric_public_key: None,
    }
}
