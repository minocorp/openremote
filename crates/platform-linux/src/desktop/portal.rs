use std::{
    fmt,
    future::Future,
    os::fd::OwnedFd,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};

use ashpd::desktop::{
    CreateSessionOptions, PersistMode, Session,
    clipboard::{Clipboard, RequestClipboardOptions},
    remote_desktop::{
        ConnectToEISOptions, DeviceType, RemoteDesktop, SelectDevicesOptions, SelectedDevices, StartOptions,
    },
    screencast::{
        CursorMode, OpenPipeWireRemoteOptions, Screencast, SelectSourcesOptions, SourceType, StartCastOptions,
    },
};
use openremote_store::SecretStore;

use super::system::Facts;
use crate::{
    bus::Bus,
    consent::{Attempt, Outcome, TokenChange, may_attempt, verdict},
    error::LinuxError,
};

pub(crate) const RESTORE_TOKEN: &str = "portal-restore-token";
const UNATTENDED_START_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PortalStream {
    pub(crate) node_id: u32,
    pub(crate) position: Option<(i32, i32)>,
    pub(crate) size: Option<(i32, i32)>,
    pub(crate) mapping_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PortalKind {
    RemoteDesktop,
    ScreenCast,
}

enum AnySession {
    Remote(Session<RemoteDesktop>),
    Cast(Session<Screencast>),
}

pub(crate) struct PortalSession {
    bus: &'static Bus,
    connection: zbus::Connection,
    session: Option<AnySession>,
    streams: Vec<PortalStream>,
    pipewire: OwnedFd,
    eis: Mutex<Option<OwnedFd>>,
    clipboard_enabled: bool,
}

pub(crate) struct Portal {
    bus: &'static Bus,
    kind: PortalKind,
    secrets: Arc<dyn SecretStore>,
    facts: Arc<Facts>,
    current: Mutex<Weak<PortalSession>>,
    listeners: Mutex<Vec<Listener>>,
}

type Listener = Box<dyn Fn(&Arc<PortalSession>) + Send + Sync>;

struct Opened {
    connection: zbus::Connection,
    session: AnySession,
    streams: Vec<PortalStream>,
    restore_token: Option<String>,
    devices: Option<DeviceType>,
    clipboard_enabled: bool,
    pipewire: OwnedFd,
    eis: Option<OwnedFd>,
}

enum Failure {
    Refused,
    Broken(LinuxError),
}

impl Portal {
    pub(crate) fn new(
        bus: &'static Bus,
        kind: PortalKind,
        secrets: Arc<dyn SecretStore>,
        facts: Arc<Facts>,
    ) -> Arc<Self> {
        let has_token = matches!(secrets.get(RESTORE_TOKEN), Ok(Some(_)));
        facts.set_consent_required(!has_token);
        Arc::new(Self {
            bus,
            kind,
            secrets,
            facts,
            current: Mutex::new(Weak::new()),
            listeners: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn current(&self) -> Option<Arc<PortalSession>> {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .upgrade()
    }

    pub(crate) fn on_open(&self, listener: Listener) {
        self.listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(listener);
    }

    pub(crate) fn open(&self) -> Result<Arc<PortalSession>, LinuxError> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(session) = current.upgrade() {
            return Ok(session);
        }
        let session = Arc::new(self.start(Attempt::Unattended)?);
        *current = Arc::downgrade(&session);
        drop(current);
        for listener in self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            listener(&session);
        }
        Ok(session)
    }

    pub(crate) fn ask_consent(&self) -> Result<(), LinuxError> {
        let _session = self.start(Attempt::Attended)?;
        Ok(())
    }

    fn start(&self, attempt: Attempt) -> Result<PortalSession, LinuxError> {
        let token = self
            .secrets
            .get(RESTORE_TOKEN)?
            .and_then(|bytes| String::from_utf8(bytes).ok());
        if !may_attempt(attempt, token.is_some()) {
            self.facts.set_consent_required(true);
            return Err(LinuxError::NotAllowed("screen sharing consent"));
        }
        let kind = self.kind;
        let result = self.bus.run(async move {
            Ok(match kind {
                PortalKind::RemoteDesktop => open_remote_desktop(token, attempt).await,
                PortalKind::ScreenCast => open_screen_cast(token, attempt).await,
            })
        })?;
        let (outcome, opened) = match result {
            Ok(opened) => (
                Outcome::Started {
                    restore_token: opened.restore_token.clone(),
                },
                Ok(opened),
            ),
            Err(Failure::Refused) => (
                Outcome::Refused,
                Err(LinuxError::NotAllowed("screen sharing consent")),
            ),
            Err(Failure::Broken(error)) => (Outcome::Failed, Err(error)),
        };
        let verdict = verdict(outcome);
        match verdict.token {
            TokenChange::Replace(token) => self.secrets.put(RESTORE_TOKEN, token.as_bytes())?,
            TokenChange::Remove => self.secrets.delete(RESTORE_TOKEN)?,
            TokenChange::Keep => {}
        }
        if let Some(required) = verdict.consent_required {
            self.facts.set_consent_required(required);
        }
        let opened = opened?;
        if let Some(devices) = opened.devices {
            self.facts
                .set_input_granted(devices.contains(DeviceType::KEYBOARD | DeviceType::POINTER));
        }
        Ok(PortalSession {
            bus: self.bus,
            connection: opened.connection,
            streams: opened.streams,
            clipboard_enabled: opened.clipboard_enabled,
            session: Some(opened.session),
            pipewire: opened.pipewire,
            eis: Mutex::new(opened.eis),
        })
    }
}

impl fmt::Debug for Portal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Portal")
            .field("open", &self.current().is_some())
            .finish_non_exhaustive()
    }
}

fn portal_stream(stream: &ashpd::desktop::screencast::Stream) -> PortalStream {
    PortalStream {
        node_id: stream.pipe_wire_node_id(),
        position: stream.position(),
        size: stream.size(),
        mapping_id: stream.mapping_id().map(str::to_owned),
    }
}

fn broken(what: &'static str) -> impl FnOnce(ashpd::Error) -> Failure {
    move |error| Failure::Broken(LinuxError::failed(what, error))
}

fn answered(what: &'static str) -> impl FnOnce(ashpd::Error) -> Failure {
    move |error| match error {
        ashpd::Error::Response(_) => Failure::Refused,
        other => Failure::Broken(LinuxError::failed(what, other)),
    }
}

async fn session_bus() -> Result<zbus::Connection, Failure> {
    zbus::Connection::session()
        .await
        .map_err(|error| Failure::Broken(LinuxError::failed("session bus", error)))
}

async fn within_wait<T>(
    attempt: Attempt,
    start: impl Future<Output = Result<T, Failure>>,
) -> Result<T, Failure> {
    match attempt {
        Attempt::Attended => start.await,
        Attempt::Unattended => tokio::time::timeout(UNATTENDED_START_WAIT, start)
            .await
            .map_err(|_| Failure::Refused)?,
    }
}

async fn open_screen_cast(token: Option<String>, attempt: Attempt) -> Result<Opened, Failure> {
    let connection = session_bus().await?;
    let cast = Screencast::with_connection(connection.clone())
        .await
        .map_err(broken("ScreenCast portal"))?;
    let session = cast
        .create_session(CreateSessionOptions::default())
        .await
        .map_err(broken("ScreenCast.CreateSession"))?;
    let started = async {
        cast.select_sources(
            &session,
            SelectSourcesOptions::default()
                .set_sources(SourceType::MONITOR)
                .set_cursor_mode(CursorMode::METADATA)
                .set_multiple(true)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token.as_deref()),
        )
        .await
        .map_err(broken("ScreenCast.SelectSources"))?
        .response()
        .map_err(answered("ScreenCast.SelectSources"))?;
        within_wait(attempt, async {
            cast.start(&session, None, StartCastOptions::default())
                .await
                .map_err(broken("ScreenCast.Start"))?
                .response()
                .map_err(answered("ScreenCast.Start"))
        })
        .await
    }
    .await;
    let streams = match started {
        Ok(streams) => streams,
        Err(failure) => {
            let _ = session.close().await;
            return Err(failure);
        }
    };
    let pipewire = cast
        .open_pipe_wire_remote(&session, OpenPipeWireRemoteOptions::default())
        .await
        .map_err(broken("ScreenCast.OpenPipeWireRemote"))?;
    Ok(Opened {
        connection,
        session: AnySession::Cast(session),
        streams: streams.streams().iter().map(portal_stream).collect(),
        restore_token: streams.restore_token().map(str::to_owned),
        devices: None,
        clipboard_enabled: false,
        pipewire,
        eis: None,
    })
}

async fn open_remote_desktop(token: Option<String>, attempt: Attempt) -> Result<Opened, Failure> {
    let connection = session_bus().await?;
    let remote = RemoteDesktop::with_connection(connection.clone())
        .await
        .map_err(broken("RemoteDesktop portal"))?;
    let cast = Screencast::with_connection(connection.clone())
        .await
        .map_err(broken("ScreenCast portal"))?;
    let session = remote
        .create_session(CreateSessionOptions::default())
        .await
        .map_err(broken("RemoteDesktop.CreateSession"))?;
    let started = select_and_start(&remote, &cast, &connection, &session, token, attempt).await;
    let selected = match started {
        Ok(selected) => selected,
        Err(failure) => {
            let _ = session.close().await;
            return Err(failure);
        }
    };
    let eis = remote
        .connect_to_eis(&session, ConnectToEISOptions::default())
        .await
        .map_err(broken("RemoteDesktop.ConnectToEIS"))?;
    let pipewire = cast
        .open_pipe_wire_remote(&session, OpenPipeWireRemoteOptions::default())
        .await
        .map_err(broken("ScreenCast.OpenPipeWireRemote"))?;
    Ok(Opened {
        connection,
        streams: selected.streams().iter().map(portal_stream).collect(),
        restore_token: selected.restore_token().map(str::to_owned),
        devices: Some(selected.devices()),
        clipboard_enabled: selected.is_clipboard_enabled(),
        session: AnySession::Remote(session),
        pipewire,
        eis: Some(eis),
    })
}

async fn select_and_start(
    remote: &RemoteDesktop,
    cast: &Screencast,
    connection: &zbus::Connection,
    session: &Session<RemoteDesktop>,
    token: Option<String>,
    attempt: Attempt,
) -> Result<SelectedDevices, Failure> {
    remote
        .select_devices(
            session,
            SelectDevicesOptions::default()
                .set_devices(DeviceType::KEYBOARD | DeviceType::POINTER)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token.as_deref()),
        )
        .await
        .map_err(broken("RemoteDesktop.SelectDevices"))?
        .response()
        .map_err(answered("RemoteDesktop.SelectDevices"))?;
    cast.select_sources(
        session,
        SelectSourcesOptions::default()
            .set_sources(SourceType::MONITOR | SourceType::VIRTUAL)
            .set_cursor_mode(CursorMode::METADATA)
            .set_multiple(true),
    )
    .await
    .map_err(broken("ScreenCast.SelectSources"))?
    .response()
    .map_err(answered("ScreenCast.SelectSources"))?;
    if let Ok(clipboard) = Clipboard::with_connection(connection.clone()).await
        && let Err(error) = clipboard
            .request(session, RequestClipboardOptions::default())
            .await
    {
        tracing::debug!(%error, "the clipboard portal refused RequestClipboard");
    }
    within_wait(attempt, async {
        remote
            .start(session, None, StartOptions::default())
            .await
            .map_err(broken("RemoteDesktop.Start"))?
            .response()
            .map_err(answered("RemoteDesktop.Start"))
    })
    .await
}

impl PortalSession {
    pub(crate) fn streams(&self) -> &[PortalStream] {
        &self.streams
    }

    pub(crate) fn pipewire_remote(&self) -> Result<OwnedFd, LinuxError> {
        Ok(self.pipewire.try_clone()?)
    }

    pub(crate) fn take_eis(&self) -> Option<OwnedFd> {
        self.eis.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    pub(crate) const fn connection(&self) -> &zbus::Connection {
        &self.connection
    }

    pub(crate) const fn clipboard_enabled(&self) -> bool {
        self.clipboard_enabled
    }

    pub(crate) fn session(&self) -> Option<&Session<RemoteDesktop>> {
        match self.session.as_ref()? {
            AnySession::Remote(session) => Some(session),
            AnySession::Cast(_) => None,
        }
    }
}

impl fmt::Debug for PortalSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PortalSession")
            .field("streams", &self.streams)
            .field("clipboard_enabled", &self.clipboard_enabled)
            .finish_non_exhaustive()
    }
}

impl Drop for PortalSession {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            self.bus.spawn_task(async move {
                let closed = match session {
                    AnySession::Remote(session) => session.close().await,
                    AnySession::Cast(session) => session.close().await,
                };
                if let Err(error) = closed {
                    tracing::debug!(%error, "closing the portal session failed");
                }
            });
        }
    }
}
