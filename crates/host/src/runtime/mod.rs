mod backends;
mod blocking;
mod conn;
mod host;
mod ring;
mod session;
mod tailnet;
mod transfer;

use std::future::pending;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use ::ring::rand::{SecureRandom, SystemRandom};
use openremote_auth::{Fingerprint, certificate_fingerprint, generate_tls_identity};
use openremote_media::{ClipboardBackend, Clock, Handoff, HandoffDone, InputBackend};
use openremote_proto::ipc::{FailedReason, HostStatus, app_message, hostd_message};
use openremote_store::{Paths, SecretStore, load};
use openremote_transport::{Identity, server_config, server_tls};
use parking_lot::Mutex;
use quinn::Connection;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use self::backends::{BackendOp, Backends};
use self::host::Executor;
use self::ring::Rings;
use crate::control::{Reply, Request};
use crate::error::HostError;
use crate::input::InputSignal;
use crate::machine::{ConnId, Device, HostMachine, HostSetup, HostSignal, MIN_VIEWER_MINOR, Pull};
use crate::media::MediaSignal;
use crate::platform::HostPlatform;

const PORT: u16 = 41_900;
const START_BPS: u64 = 10_000_000;
const CERTIFICATE_SECRET: &str = "host-tls-certificate";
const KEY_SECRET: &str = "host-tls-private-key";

async fn sleep_until(clock: &Clock, deadline_us: Option<u64>) {
    match deadline_us {
        Some(deadline_us) => tokio::time::sleep(clock.until(deadline_us)).await,
        None => pending().await,
    }
}

#[derive(Debug)]
pub(crate) enum Inbound {
    Signal(HostSignal),
    Connected(Connection),
    Closed(ConnId),
    Request {
        request: Request,
        reply: oneshot::Sender<Reply>,
    },
    Pull {
        conn: ConnId,
        pull: Pull,
        reply: oneshot::Sender<bool>,
    },
}

#[derive(Debug)]
pub(crate) struct Routes {
    pub(crate) conn: ConnId,
    pub(crate) media: mpsc::UnboundedSender<MediaSignal>,
    pub(crate) input: mpsc::UnboundedSender<InputSignal>,
}

pub(crate) struct Shared {
    pub(crate) inbound: mpsc::UnboundedSender<Inbound>,
    pub(crate) routes: Mutex<Option<Routes>>,
    pub(crate) input: Mutex<Box<dyn InputBackend>>,
    pub(crate) clipboard: Mutex<Box<dyn ClipboardBackend>>,
    pub(crate) backend: Mutex<std::sync::mpsc::Sender<(BackendOp, HandoffDone)>>,
    pub(crate) host_files: Mutex<Option<(u64, Vec<PathBuf>)>>,
    pub(crate) rings: Rings,
    pub(crate) clock: Clock,
    pub(crate) paths: Arc<dyn Paths>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared").finish_non_exhaustive()
    }
}

impl Shared {
    pub(crate) fn signal(&self, signal: HostSignal) {
        let _ = self.inbound.send(Inbound::Signal(signal));
    }

    pub(crate) fn signal_from(&self, conn: ConnId, signal: HostSignal) {
        let routes = self.routes.lock();
        if routes.as_ref().is_some_and(|routes| routes.conn == conn) {
            let _ = self.inbound.send(Inbound::Signal(signal));
        }
    }

    pub(crate) fn to_media(&self, signal: MediaSignal) {
        if let Some(routes) = self.routes.lock().as_ref() {
            let _ = routes.media.send(signal);
        }
    }

    pub(crate) fn to_input(&self, conn: ConnId, signal: InputSignal) {
        if let Some(routes) = self.routes.lock().as_ref().filter(|routes| routes.conn == conn) {
            let _ = routes.input.send(signal);
        }
    }

    pub(crate) fn to_media_from(&self, conn: ConnId, signal: MediaSignal) {
        if let Some(routes) = self.routes.lock().as_ref().filter(|routes| routes.conn == conn) {
            let _ = routes.media.send(signal);
        }
    }

    pub(crate) fn backend(&self, op: BackendOp) {
        self.hand_to_backend(op).wait();
    }

    pub(crate) fn backend_from(&self, conn: ConnId, op: BackendOp) {
        let routes = self.routes.lock();
        if routes.as_ref().is_some_and(|routes| routes.conn == conn) {
            let handoff = self.hand_to_backend(op);
            drop(routes);
            handoff.wait();
        }
    }

    fn hand_to_backend(&self, op: BackendOp) -> Handoff {
        let (handoff, done) = self.clock.hand_off();
        let _ = self.backend.lock().send((op, done));
        handoff
    }
}

#[derive(Debug)]
pub struct Runtime {
    inbound: mpsc::UnboundedSender<Inbound>,
    status: watch::Receiver<HostStatus>,
    driver: JoinHandle<()>,
}

#[derive(Debug)]
pub struct StatusUpdates(watch::Receiver<HostStatus>);

impl StatusUpdates {
    pub fn snapshot(&mut self) -> HostStatus {
        self.0.borrow_and_update().clone()
    }

    pub async fn next(&mut self) -> Option<HostStatus> {
        self.0.changed().await.ok()?;
        Some(self.0.borrow_and_update().clone())
    }
}

pub(crate) fn publish(published: &watch::Sender<HostStatus>, status: HostStatus) {
    published.send_if_modified(|current| {
        let changed = *current != status;
        if changed {
            *current = status;
        }
        changed
    });
}

impl Runtime {
    pub fn start(platform: HostPlatform) -> Result<Self, HostError> {
        let host_dir = platform.paths.host_data().to_path_buf();
        let config = load(&host_dir.join(host::CONFIG_FILE))?;
        let approved = load(&host_dir.join(host::APPROVED_FILE))?;
        let journal = host_dir.join(backends::JOURNAL_FILE).exists();
        let (certificate, key) = identity(&*platform.secrets)?;
        let host_key: Fingerprint = certificate_fingerprint(&certificate)?;
        let server = server_config(&server_tls(&Identity::new(certificate, key))?, START_BPS);
        let (inbound, inbox) = mpsc::unbounded_channel();
        let (backend, ops) = std::sync::mpsc::channel();
        let shared = Arc::new(Shared {
            inbound: inbound.clone(),
            routes: Mutex::new(None),
            input: Mutex::new(platform.input),
            clipboard: Mutex::new(platform.clipboard),
            backend: Mutex::new(backend),
            host_files: Mutex::new(None),
            rings: Rings::default(),
            clock: platform.clock,
            paths: platform.paths,
        });
        let machine = HostMachine::new(HostSetup {
            device: Device {
                name: platform.device_name,
                os: platform.device_os,
                app_version: platform.app_version.clone(),
            },
            backend: platform.backend,
            unsupported: platform.unsupported,
            caps: platform.stream.caps(),
            host_key,
            downloads: platform.downloads,
            config,
            approved,
            system: platform.system.state(),
            displays: platform.displays.displays(),
            seed: seed(),
            min_viewer_minor: MIN_VIEWER_MINOR,
        });
        let backends = Backends {
            stream: platform.stream,
            displays: platform.displays,
            system: platform.system,
            audio: platform.audio,
            setup: platform.setup,
            journal: host_dir.join(backends::JOURNAL_FILE),
            shared: shared.clone(),
            runtime: tokio::runtime::Handle::current(),
        };
        let backend_thread = std::thread::Builder::new()
            .name("openremote-host-backends".to_owned())
            .spawn(move || backends.run(&ops))
            .map_err(HostError::Thread)?;
        let (status_tx, status) = watch::channel(HostStatus::default());
        let executor = Executor::new(
            shared,
            platform.local_api,
            platform.network,
            server,
            status_tx,
            host_dir,
            platform.app_version,
        );
        let driver = tokio::spawn(host::drive(machine, executor, inbox, journal, backend_thread));
        Ok(Self {
            inbound,
            status,
            driver,
        })
    }

    pub async fn request(&self, request: Request) -> Reply {
        let (reply, answer) = oneshot::channel();
        if self.inbound.send(Inbound::Request { request, reply }).is_err() {
            return stopped();
        }
        answer.await.unwrap_or_else(|_| stopped())
    }

    pub async fn serve_ipc(&self, message: app_message::Msg) -> hostd_message::Msg {
        match Request::from_ipc(message) {
            Ok(request) => self.request(request).await.into_ipc(),
            Err(reply) => reply.into_ipc(),
        }
    }

    pub fn status(&self) -> HostStatus {
        self.status.borrow().clone()
    }

    pub fn subscribe(&self) -> StatusUpdates {
        StatusUpdates(self.status.clone())
    }

    pub async fn shutdown(self) {
        let _ = self.inbound.send(Inbound::Signal(HostSignal::Shutdown));
        let _ = self.driver.await;
    }
}

fn stopped() -> Reply {
    Reply::Failed {
        reason: FailedReason::Internal,
        detail: HostError::Stopped.to_string(),
    }
}

fn identity(secrets: &dyn SecretStore) -> Result<(Vec<u8>, Vec<u8>), HostError> {
    if let (Some(certificate), Some(key)) = (secrets.get(CERTIFICATE_SECRET)?, secrets.get(KEY_SECRET)?) {
        return Ok((certificate, key));
    }
    let generated = generate_tls_identity(SystemTime::now())?;
    secrets.put(CERTIFICATE_SECRET, &generated.certificate_der)?;
    secrets.put(KEY_SECRET, &generated.private_key_der)?;
    Ok((generated.certificate_der, generated.private_key_der))
}

fn seed() -> [u8; 32] {
    let mut seed = [0; 32];
    let _ = SystemRandom::new().fill(&mut seed);
    seed
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use futures::FutureExt;
    use openremote_store::testing::DirPaths;
    use openremote_testkit::{FakeClipboard, FakeInput};

    use super::*;
    use crate::media::StreamCall;

    const TAKEN_OVER: ConnId = ConnId(1);
    const TAKING_OVER: ConnId = ConnId(2);

    struct Wiring {
        shared: Shared,
        ops: std::sync::mpsc::Receiver<(BackendOp, HandoffDone)>,
        inbox: mpsc::UnboundedReceiver<Inbound>,
    }

    fn routed_to(conn: Option<ConnId>) -> Wiring {
        let (inbound, inbox) = mpsc::unbounded_channel();
        let (backend, ops) = std::sync::mpsc::channel();
        let routes = conn.map(|conn| Routes {
            conn,
            media: mpsc::unbounded_channel().0,
            input: mpsc::unbounded_channel().0,
        });
        let shared = Shared {
            inbound,
            routes: Mutex::new(routes),
            input: Mutex::new(Box::new(FakeInput::default())),
            clipboard: Mutex::new(Box::new(FakeClipboard::default())),
            backend: Mutex::new(backend),
            host_files: Mutex::new(None),
            rings: Rings::default(),
            clock: Clock::new(|| 0),
            paths: Arc::new(DirPaths::new(Path::new("/fake/host"))),
        };
        Wiring { shared, ops, inbox }
    }

    fn set_bitrate(wiring: &Wiring, from: ConnId, bps: u32) {
        wiring
            .shared
            .backend_from(from, BackendOp::Call(StreamCall::SetBitrate(bps)));
        wiring.shared.signal_from(from, HostSignal::Bitrate(bps));
    }

    #[test]
    fn a_link_that_no_longer_owns_the_stream_cannot_set_its_bitrate() {
        for owner in [None, Some(TAKING_OVER)] {
            let mut wiring = routed_to(owner);
            set_bitrate(&wiring, TAKEN_OVER, 1_233_071);
            assert!(wiring.ops.try_recv().is_err(), "owner {owner:?}");
            assert!(wiring.inbox.try_recv().is_err(), "owner {owner:?}");
        }
    }

    #[test]
    fn the_link_that_owns_the_stream_sets_the_encoder_and_session_bitrate() {
        let mut wiring = routed_to(Some(TAKING_OVER));
        set_bitrate(&wiring, TAKING_OVER, 10_116_110);
        assert!(matches!(
            wiring.ops.try_recv(),
            Ok((BackendOp::Call(StreamCall::SetBitrate(10_116_110)), _))
        ));
        assert!(matches!(
            wiring.inbox.try_recv(),
            Ok(Inbound::Signal(HostSignal::Bitrate(10_116_110)))
        ));
    }

    fn enabled(enabled: bool) -> HostStatus {
        HostStatus {
            enabled,
            ..HostStatus::default()
        }
    }

    #[test]
    fn a_snapshot_holds_every_change_before_it_and_is_not_heard_again() {
        let (published, receiver) = watch::channel(enabled(false));
        let mut updates = StatusUpdates(receiver);
        publish(&published, enabled(true));
        assert_eq!(updates.snapshot(), enabled(true));
        assert_eq!(updates.next().now_or_never(), None);
    }

    #[test]
    fn every_change_after_a_snapshot_is_heard() {
        let (published, receiver) = watch::channel(enabled(false));
        let mut updates = StatusUpdates(receiver);
        updates.snapshot();
        publish(&published, enabled(true));
        assert_eq!(updates.next().now_or_never(), Some(Some(enabled(true))));
    }

    #[test]
    fn publishing_the_status_already_published_is_not_a_change() {
        let (published, receiver) = watch::channel(enabled(false));
        let mut updates = StatusUpdates(receiver);
        updates.snapshot();
        publish(&published, enabled(false));
        assert_eq!(updates.next().now_or_never(), None);
    }
}
