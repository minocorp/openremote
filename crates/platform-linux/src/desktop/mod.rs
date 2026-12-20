mod capture;
mod displays;
mod logind;
mod notify;
pub(crate) mod portal;
mod setup;
mod system;

use std::{fmt, path::PathBuf, sync::Arc};

use ashpd::desktop::{remote_desktop::RemoteDesktop, screencast::Screencast};
use openremote_media::{ClipboardBackend, DisplayBackend, IndicatorText, InputBackend, SystemBackend};
use openremote_proto::ipc::Backend;
use openremote_store::SecretStore;

use self::{
    capture::PortalCapture,
    displays::PortalDisplays,
    portal::{Portal, PortalKind},
    setup::PortalSetup,
    system::{DesktopSystem, Facts, Inhibitor},
};
use crate::{
    absent::{NoClipboard, NoDisplays, NoInput, NoStream, NoSystem},
    bus::Bus,
    capture::CaptureSource,
    conditions::{Desktop, capture_stops_when_locked},
    encode,
    error::LinuxError,
    host::{HostBackends, NoSetup, SetupRunner},
    pipewire::PipeWireAudio,
    portal_io::{EisInput, PortalClipboard},
    session::{LinuxBackend, SessionFacts, SessionType, select_backend, unsupported_reason},
    stream::CaptureStreamBackend,
    viewer,
    wlroots::{self, WaylandOutputs},
    x11,
};

pub struct HostOptions {
    pub secrets: Arc<dyn SecretStore>,
    pub cache_dir: PathBuf,
    pub indicator: IndicatorText,
}

impl fmt::Debug for HostOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HostOptions")
            .field("cache_dir", &self.cache_dir)
            .field("indicator", &self.indicator)
            .finish_non_exhaustive()
    }
}

struct Parts {
    capture: Box<dyn CaptureSource>,
    input: Box<dyn InputBackend>,
    displays: Box<dyn DisplayBackend>,
    clipboard: Box<dyn ClipboardBackend>,
    setup: Box<dyn SetupRunner>,
    facts: Arc<Facts>,
}

pub fn open_host(options: HostOptions) -> HostBackends {
    let facts = detect();
    let backend = select_backend(&facts);
    let mut caps = encode::encode_caps(&options.cache_dir);
    caps.decode = viewer::decode_caps();
    let unsupported = unsupported_reason(backend, !caps.encode.is_empty());
    let opened = backend.map(|backend| (backend, open_parts(backend, &options)));
    match opened {
        Some((backend, Ok(parts))) => {
            let inhibitor = match backend {
                LinuxBackend::Portal => Inhibitor::Portal,
                LinuxBackend::Wlroots | LinuxBackend::X11 | LinuxBackend::System => Inhibitor::Logind,
            };
            let system: Box<dyn SystemBackend> =
                match DesktopSystem::start(parts.facts, inhibitor, options.indicator) {
                    Ok(system) => Box::new(system),
                    Err(error) => {
                        tracing::warn!(%error, "session services are unavailable");
                        Box::new(NoSystem)
                    }
                };
            HostBackends {
                stream: Box::new(CaptureStreamBackend::new(parts.capture, caps)),
                input: parts.input,
                displays: parts.displays,
                audio: Box::new(PipeWireAudio::new()),
                clipboard: parts.clipboard,
                system,
                setup: parts.setup,
                backend: Backend::from(backend),
                unsupported,
            }
        }
        Some((backend, Err(error))) => {
            tracing::error!(%error, ?backend, "the host backend could not be opened");
            unsupported_host(Backend::from(backend))
        }
        None => unsupported_host(Backend::Unspecified),
    }
}

fn unsupported_host(backend: Backend) -> HostBackends {
    HostBackends {
        stream: Box::new(NoStream),
        input: Box::new(NoInput),
        displays: Box::new(NoDisplays),
        audio: Box::new(crate::absent::NoAudio),
        clipboard: Box::new(NoClipboard),
        system: Box::new(NoSystem),
        setup: Box::new(NoSetup),
        backend,
        unsupported: unsupported_reason(None, false),
    }
}

fn open_parts(backend: LinuxBackend, options: &HostOptions) -> Result<Parts, LinuxError> {
    let desktop = Desktop::from_env_value(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref());
    let facts = Facts::new(capture_stops_when_locked(backend, desktop), true);
    match backend {
        LinuxBackend::X11 => {
            let parts = x11::open()?;
            Ok(Parts {
                capture: parts.capture,
                input: parts.input,
                displays: parts.displays,
                clipboard: parts.clipboard,
                setup: Box::new(NoSetup),
                facts,
            })
        }
        LinuxBackend::Wlroots => {
            let parts = wlroots::open()?;
            let outputs = Arc::new(WaylandOutputs::open()?);
            let portal = Portal::new(
                Bus::shared()?,
                PortalKind::ScreenCast,
                Arc::clone(&options.secrets),
                Arc::clone(&facts),
            );
            Ok(Parts {
                capture: Box::new(PortalCapture::new(Arc::clone(&portal), outputs)),
                input: parts.input,
                displays: parts.displays,
                clipboard: parts.clipboard,
                setup: Box::new(PortalSetup::new(portal)),
                facts,
            })
        }
        LinuxBackend::Portal => {
            let outputs = Arc::new(WaylandOutputs::open()?);
            let portal = Portal::new(
                Bus::shared()?,
                PortalKind::RemoteDesktop,
                Arc::clone(&options.secrets),
                Arc::clone(&facts),
            );
            Ok(Parts {
                capture: Box::new(PortalCapture::new(Arc::clone(&portal), Arc::clone(&outputs))),
                input: Box::new(EisInput::new(Arc::clone(&portal), Arc::clone(&outputs))),
                displays: Box::new(PortalDisplays::new(outputs)),
                clipboard: Box::new(PortalClipboard::new(Arc::clone(&portal))),
                setup: Box::new(PortalSetup::new(portal)),
                facts,
            })
        }
        LinuxBackend::System => Err(LinuxError::Unavailable("system mode outside --system")),
    }
}

fn detect() -> SessionFacts {
    let session_type = SessionType::from_env_value(std::env::var("XDG_SESSION_TYPE").ok().as_deref());
    let (remote_desktop_version, screencast) = match Bus::shared() {
        Ok(bus) => bus
            .run(async { Ok(portal_versions().await) })
            .unwrap_or((None, false)),
        Err(_) => (None, false),
    };
    let virtual_input = session_type == SessionType::Wayland
        && remote_desktop_version.is_none()
        && wlroots::virtual_input_available();
    SessionFacts {
        system_mode: false,
        session_type,
        remote_desktop_version,
        screencast,
        virtual_input,
    }
}

async fn portal_versions() -> (Option<u32>, bool) {
    let Ok(connection) = zbus::Connection::session().await else {
        return (None, false);
    };
    let remote = RemoteDesktop::with_connection(connection.clone())
        .await
        .ok()
        .map(|portal| portal.version())
        .filter(|version| *version > 0);
    let cast = Screencast::with_connection(connection)
        .await
        .is_ok_and(|portal| portal.version() > 0);
    (remote, cast)
}
