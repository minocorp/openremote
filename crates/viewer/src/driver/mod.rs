mod audio;
mod blocking;
mod clipboard;
mod connector;
mod files;
mod light;
mod link;
mod media;
mod probe;
mod watch;

use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use openremote_auth::{BiometricKey, Fingerprint};
use openremote_media::{AudioOutputFactory, ClipboardBackend, Clock, PresenterFactory, Size, Surface};
use openremote_proto::StateMachine;
use openremote_store::Paths;
use openremote_transport::biometric_exporter;
use quinn::Connection;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use self::audio::AudioThread;
use self::clipboard::ClipboardThread;
pub use self::connector::Connector;
use self::files::TransferIo;
use self::link::{Internal, LinkIo};
use self::media::MediaThread;
pub use self::probe::Prober;
pub use self::watch::WatchHandle;
use crate::error::ViewerError;
use crate::input::ShellInput;
use crate::session::{
    Command, LinkId, Session, SessionAction, SessionConfig, SessionEvent, SignFailure, SurfaceChange, Update,
};
use crate::stats::{StatsRing, StatsSample};

pub struct SessionDeps {
    pub connector: Connector,
    pub address: SocketAddr,
    pub biometric: Option<Arc<dyn BiometricKey>>,
    pub clipboard: Option<Box<dyn ClipboardBackend>>,
    pub audio: Option<Arc<dyn AudioOutputFactory>>,
    pub clock: Clock,
    pub paths: Arc<dyn Paths>,
}

impl fmt::Debug for SessionDeps {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionDeps")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct SessionHandle {
    requests: UnboundedSender<SessionEvent>,
    media: MediaThread,
    stats: Arc<Mutex<StatsRing>>,
}

impl SessionHandle {
    pub fn spawn(
        mut config: SessionConfig,
        deps: SessionDeps,
    ) -> Result<(Self, UnboundedReceiver<Update>), ViewerError> {
        let (requests, request_inbox) = mpsc::unbounded_channel();
        let (internal, internal_inbox) = mpsc::unbounded_channel();
        let (updates, update_outbox) = mpsc::unbounded_channel();
        config.viewer.biometric_public_key = deps.biometric.as_ref().map(|key| key.public_key().to_vec());
        let clock = deps.clock;
        let media = MediaThread::spawn(internal.clone(), clock.clone())?;
        let audio = deps
            .audio
            .map(|factory| AudioThread::spawn(factory, clock.clone()))
            .transpose()?;
        let clipboard = deps
            .clipboard
            .map(|backend| ClipboardThread::spawn(backend, clock.clone()))
            .transpose()?;
        let stats = Arc::new(Mutex::new(StatsRing::default()));
        let driver = Driver {
            connector: deps.connector,
            address: deps.address,
            biometric: deps.biometric,
            transfers: TransferIo::new(clipboard, internal.clone(), deps.paths, clock.clone()),
            internal,
            updates,
            links: HashMap::new(),
            media: media.clone(),
            audio,
            stats: Arc::clone(&stats),
            clock,
        };
        tokio::spawn(driver.run(Session::new(config), request_inbox, internal_inbox));
        Ok((
            Self {
                requests,
                media,
                stats,
            },
            update_outbox,
        ))
    }

    fn send(&self, event: SessionEvent) -> Result<(), ViewerError> {
        self.requests.send(event).map_err(|_| ViewerError::Closed)
    }

    pub fn command(&self, command: Command) -> Result<(), ViewerError> {
        self.send(SessionEvent::Command(command))
    }

    pub fn input(&self, input: ShellInput) -> Result<(), ViewerError> {
        self.send(SessionEvent::Input(input))
    }

    pub fn attach_surface(
        &self,
        factory: &dyn PresenterFactory,
        surface: Surface,
        refresh_millihz: u32,
    ) -> Result<(), ViewerError> {
        self.media.attach(factory, surface)?;
        self.send(SessionEvent::Surface(SurfaceChange::Attached {
            size: surface.size,
            scale_milli: surface.scale_milli,
            refresh_millihz,
        }))
    }

    pub fn resize_surface(&self, size: Size, scale_milli: u32) -> Result<(), ViewerError> {
        self.send(SessionEvent::Surface(SurfaceChange::Resized {
            size,
            scale_milli,
        }))
    }

    pub fn detach_surface(&self) -> Result<(), ViewerError> {
        self.media.detach();
        self.send(SessionEvent::Surface(SurfaceChange::Detached))
    }

    pub fn stats(&self) -> Vec<StatsSample> {
        self.stats.lock().map_or_default(|ring| ring.samples())
    }
}

struct Driver {
    connector: Connector,
    address: SocketAddr,
    biometric: Option<Arc<dyn BiometricKey>>,
    internal: UnboundedSender<Internal>,
    updates: UnboundedSender<Update>,
    links: HashMap<LinkId, LinkIo>,
    media: MediaThread,
    audio: Option<AudioThread>,
    transfers: TransferIo,
    stats: Arc<Mutex<StatsRing>>,
    clock: Clock,
}

impl Driver {
    async fn run(
        mut self,
        mut session: Session,
        mut requests: UnboundedReceiver<SessionEvent>,
        mut internal: UnboundedReceiver<Internal>,
    ) {
        let mut actions = Vec::new();
        loop {
            let deadline = session.next_deadline();
            let event = tokio::select! {
                request = requests.recv() => {
                    let Some(event) = request else {
                        break;
                    };
                    event
                }
                Some(item) = internal.recv() => self.receive(item),
                () = sleep_until(&self.clock, deadline) => SessionEvent::Timer,
            };
            session.handle(self.clock.now_us(), event, &mut actions);
            for action in actions.drain(..) {
                self.execute(action);
            }
        }
    }

    fn receive(&mut self, item: Internal) -> SessionEvent {
        match item {
            Internal::Event(event) => *event,
            Internal::Opened { link, opened } => {
                let fingerprint = opened.fingerprint;
                self.links
                    .insert(link, LinkIo::start(link, *opened, &self.internal));
                SessionEvent::Connected { link, fingerprint }
            }
            Internal::Requested { sender, request } => {
                SessionEvent::Transfer(self.transfers.requested(sender, request))
            }
            Internal::PasteWanted { format, reply } => {
                SessionEvent::Transfer(self.transfers.paste_wanted(format, reply))
            }
        }
    }

    fn connection(&self, link: LinkId) -> Option<Connection> {
        self.links.get(&link).map(|io| io.connection().clone())
    }

    fn deliver(&self, task: impl Future<Output = SessionEvent> + Send + 'static) {
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let _ = internal.send(Internal::event(task.await));
        });
    }

    fn execute(&mut self, action: SessionAction) {
        match action {
            SessionAction::Connect { link, pin } => self.connect(link, pin),
            SessionAction::CheckVersion { pin } => {
                let connector = self.connector.clone();
                let address = self.address;
                self.deliver(
                    async move { SessionEvent::VersionChecked(connector.version(address, pin).await) },
                );
            }
            SessionAction::Send { link, message } => {
                if let Some(io) = self.links.get(&link) {
                    io.send(message);
                }
            }
            SessionAction::OpenInput { link } => {
                if let Some(io) = self.links.get_mut(&link) {
                    io.open_input();
                }
            }
            SessionAction::SendInput { link, event } => {
                if let Some(io) = self.links.get(&link) {
                    io.send_input(event);
                }
            }
            SessionAction::SendDatagram { link, datagram } => {
                if let Some(io) = self.links.get(&link) {
                    io.send_datagram(&datagram);
                }
            }
            SessionAction::Sign { link } => {
                let key = self.biometric.clone();
                let connection = self.connection(link);
                self.deliver(async move {
                    let result = sign(key, connection).await;
                    SessionEvent::Signed { link, result }
                });
            }
            SessionAction::MeasureRtt { link } => {
                if let Some(io) = self.links.get(&link) {
                    let event = SessionEvent::Rtt {
                        link,
                        srtt_us: io.srtt_us(),
                    };
                    let _ = self.internal.send(Internal::event(event));
                }
            }
            SessionAction::Close { link } => {
                self.links.remove(&link);
            }
            SessionAction::Present(command) => self.media.present(command),
            SessionAction::Audio(packet) => {
                if let Some(audio) = &self.audio {
                    audio.play(packet);
                }
            }
            SessionAction::Transfer { link, action } => {
                let connection = link.and_then(|link| self.connection(link));
                self.transfers.execute(connection, action);
            }
            SessionAction::Update(update) => self.update(update),
        }
    }

    fn connect(&self, link: LinkId, pin: Option<Fingerprint>) {
        let connector = self.connector.clone();
        let address = self.address;
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let item = match connector.open_control(address, pin).await {
                Ok(opened) => Internal::Opened {
                    link,
                    opened: Box::new(opened),
                },
                Err(failure) => Internal::event(SessionEvent::ConnectFailed { link, failure }),
            };
            let _ = internal.send(item);
        });
    }

    fn update(&self, update: Update) {
        if let Update::Stats(sample) = &update
            && let Ok(mut ring) = self.stats.lock()
        {
            ring.push(*sample);
        }
        let _ = self.updates.send(update);
    }
}

async fn sign(
    key: Option<Arc<dyn BiometricKey>>,
    connection: Option<Connection>,
) -> Result<Bytes, SignFailure> {
    let (Some(key), Some(connection)) = (key, connection) else {
        return Err(SignFailure::Unavailable);
    };
    let exporter = biometric_exporter(&connection).map_err(|_| SignFailure::Failed)?;
    key.sign(exporter)
        .await
        .map(Bytes::from)
        .map_err(|error| SignFailure::from(&error))
}

async fn sleep_until(clock: &Clock, deadline_us: Option<u64>) {
    match deadline_us {
        Some(deadline_us) => tokio::time::sleep(clock.until(deadline_us)).await,
        None => std::future::pending().await,
    }
}
