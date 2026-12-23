use std::collections::BTreeSet;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use openremote_auth::generate_tls_identity;
use openremote_media::{Clock, PresenterFactory, Size, Surface};
use openremote_proto::ui;
use openremote_store::{SecretStore, load};
use openremote_tailnet::LocalApi;
use openremote_viewer::{
    Connector, Identity, IdentitySource, KnownHosts, Prober, ShellInput, ViewerError, ViewerInfo,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::app::{App, Env, Event, Stored};
use crate::driver::{Deps, Driver, Sessions};
use crate::error::{AppError, SurfaceError};
use crate::platform::{Network, Platform};
use crate::settings::ViewerSettings;

const CERTIFICATE_SECRET: &str = "device-tls-certificate";
const KEY_SECRET: &str = "device-tls-private-key";
const DEFAULT_REFRESH_MILLIHZ: u32 = 60_000;
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

pub struct Core {
    runtime: Option<tokio::runtime::Runtime>,
    events: mpsc::UnboundedSender<Event>,
    shutdown: Option<oneshot::Sender<()>>,
    driver: Option<JoinHandle<()>>,
    sessions: Arc<Sessions>,
    presenters: Arc<dyn PresenterFactory>,
    refresh_millihz: u32,
}

impl fmt::Debug for Core {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Core")
            .field("sessions", &self.sessions)
            .finish_non_exhaustive()
    }
}

impl Core {
    pub fn new(
        platform: Platform,
        on_message: impl Fn(ui::FromCore) + Send + Sync + 'static,
    ) -> Result<Self, AppError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("openremote-core")
            .enable_all()
            .build()
            .map_err(AppError::Runtime)?;
        let (stored, load_failure) = stored(&platform);
        let info = ViewerInfo {
            app_version: platform.device.app_version.clone(),
            device_name: platform.device.name.clone(),
            os: platform.device.os,
            decode_caps: platform.device.decode_caps.clone(),
            screen: platform.device.screen,
            audio: platform.audio.is_some(),
            biometric_public_key: platform.biometric.as_ref().map(|key| key.public_key().to_vec()),
        };
        let refresh_millihz = Some(platform.device.screen.refresh_millihz)
            .filter(|&refresh| refresh > 0)
            .unwrap_or(DEFAULT_REFRESH_MILLIHZ);
        let sessions = Arc::new(Sessions::default());
        let (events, inbox) = mpsc::unbounded_channel();
        let (shutdown, stop) = oneshot::channel();
        let presenters = platform.presenters.clone();
        let env = Env {
            device: platform.device.clone(),
            language: platform.language,
            paths: platform.paths.clone(),
            local_api: platform.local_api.is_some(),
            host: platform.host.is_some(),
            surveys: platform.survey.is_some(),
        };
        let entered = runtime.enter();
        let viewer = viewer(&*platform.network, &*platform.secrets, &info, &platform.clock);
        let failure = viewer.as_ref().err().cloned().or(load_failure);
        let deps = Deps {
            viewer: viewer.ok(),
            network: platform.network.clone(),
            clock: platform.clock,
            wall_clock: platform.wall_clock,
            identity: if platform.local_api.is_some() {
                IdentitySource::LocalApi
            } else {
                IdentitySource::DirectoryOrQr
            },
            info,
            local_api: platform.local_api.map(LocalApi::new),
            host: platform.host.map(Arc::from),
            paths: platform.paths,
            clipboard: platform.clipboard,
            audio: platform.audio,
            biometric: platform.biometric,
            survey: platform.survey,
        };
        let _ = events.send(Event::Start { failure });
        let driver = Driver::new(
            App::new(env, stored),
            Arc::new(on_message),
            (events.clone(), inbox),
            deps,
            sessions.clone(),
        );
        let driver = tokio::spawn(driver.run(stop));
        drop(entered);
        Ok(Self {
            runtime: Some(runtime),
            events,
            shutdown: Some(shutdown),
            driver: Some(driver),
            sessions,
            presenters,
            refresh_millihz,
        })
    }

    pub fn send(&self, intent: ui::Intent) {
        let _ = self.events.send(Event::Intent(intent));
    }

    pub fn input(&self, session: u64, input: ui::Input) {
        let (Some(handle), Ok(input)) = (self.sessions.get(session), ShellInput::try_from(input)) else {
            return;
        };
        if catch_unwind(AssertUnwindSafe(|| handle.input(input))).is_err() {
            self.panicked(session);
        }
    }

    pub fn attach_surface(&self, session: u64, surface: Surface) -> Result<(), SurfaceError> {
        let handle = self.sessions.get(session).ok_or(SurfaceError::UnknownSession)?;
        let attached = catch_unwind(AssertUnwindSafe(|| {
            handle.attach_surface(&*self.presenters, surface, self.refresh_millihz)
        }));
        match attached {
            Ok(Ok(())) => Ok(()),
            Ok(Err(ViewerError::Presenter(error))) => Err(SurfaceError::Presenter(error.to_string())),
            Ok(Err(_)) => Err(SurfaceError::Closed),
            Err(_) => {
                self.panicked(session);
                Err(SurfaceError::Panicked)
            }
        }
    }

    pub fn resize_surface(&self, session: u64, size: Size, scale_milli: u32) {
        if let Some(handle) = self.sessions.get(session)
            && catch_unwind(AssertUnwindSafe(|| handle.resize_surface(size, scale_milli))).is_err()
        {
            self.panicked(session);
        }
    }

    pub fn detach_surface(&self, session: u64) {
        if let Some(handle) = self.sessions.get(session)
            && catch_unwind(AssertUnwindSafe(|| handle.detach_surface())).is_err()
        {
            self.panicked(session);
        }
    }

    pub fn shutdown(mut self) {
        self.stop();
    }

    fn panicked(&self, session: u64) {
        let _ = self.events.send(Event::SessionStopped {
            id: session,
            reason: "session-panic",
        });
    }

    fn stop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let (Some(runtime), Some(driver)) = (self.runtime.take(), self.driver.take()) else {
            return;
        };
        let stopping = std::thread::Builder::new()
            .name("openremote-core-stop".to_owned())
            .spawn(move || {
                let _ = runtime.block_on(driver);
                runtime.shutdown_timeout(SHUTDOWN_GRACE);
            });
        if let Ok(stopping) = stopping {
            let _ = stopping.join();
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.stop();
    }
}

fn stored(platform: &Platform) -> (Stored, Option<String>) {
    let paths = &*platform.paths;
    let settings = load::<ViewerSettings>(&ViewerSettings::path(paths));
    let hosts = load::<KnownHosts>(&KnownHosts::path(paths));
    let failure = (settings.is_err() || hosts.is_err()).then(|| "store-load".to_owned());
    let hosts = hosts.unwrap_or_default();
    let thumbnails: BTreeSet<String> = hosts
        .hosts
        .keys()
        .filter(|node| KnownHosts::thumbnail_path(paths, node).exists())
        .cloned()
        .collect();
    let stored = Stored {
        settings: settings.unwrap_or_default(),
        hosts,
        thumbnails,
    };
    (stored, failure)
}

fn viewer(
    network: &dyn Network,
    secrets: &dyn SecretStore,
    info: &ViewerInfo,
    clock: &Clock,
) -> Result<(Connector, Prober), String> {
    let (certificate, key) = identity(secrets).map_err(|()| "device-identity".to_owned())?;
    let connector =
        Connector::bind(network, Identity::new(certificate, key)).map_err(|_| "viewer-socket".to_owned())?;
    let prober = Prober::new(connector.clone(), info.clone(), clock.clone());
    Ok((connector, prober))
}

fn identity(secrets: &dyn SecretStore) -> Result<(Vec<u8>, Vec<u8>), ()> {
    if let (Ok(Some(certificate)), Ok(Some(key))) = (secrets.get(CERTIFICATE_SECRET), secrets.get(KEY_SECRET))
    {
        return Ok((certificate, key));
    }
    let generated = generate_tls_identity(SystemTime::now()).map_err(|_| ())?;
    secrets
        .put(CERTIFICATE_SECRET, &generated.certificate_der)
        .map_err(|_| ())?;
    secrets
        .put(KEY_SECRET, &generated.private_key_der)
        .map_err(|_| ())?;
    Ok((generated.certificate_der, generated.private_key_der))
}
