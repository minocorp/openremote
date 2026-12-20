use std::{sync::mpsc, time::Duration};

use openremote_media::{CallError, IndicatorInfo, PermissionKind, SystemBackend, SystemSink, SystemState};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use zbus::{Connection, OwnedFd, OwnedObjectPath, OwnedVariant};

use crate::{
    conditions::{HostFacts, system_state},
    error::LinuxError,
};
use openremote_media::HostCondition;

const LOGIND_DESTINATION: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";
const SEAT: &str = "seat0";
const SEAT_INTERFACE: &str = "org.freedesktop.login1.Seat";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const INHIBIT_WHAT: &str = "idle:sleep";
const INHIBIT_WHO: &str = "OpenRemote";
const INHIBIT_WHY: &str = "A remote session is active";
const INHIBIT_MODE: &str = "block";
const LOCK_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SystemFacts {
    pub(crate) screen_granted: bool,
    pub(crate) input_granted: bool,
}

pub(crate) fn state(facts: SystemFacts) -> SystemState {
    let mut state = system_state(HostFacts {
        locked_unviewable: false,
        consent_required: false,
        input_granted: facts.input_granted,
    });
    if !facts.screen_granted {
        state.conditions.push(HostCondition::ScreenPermissionMissing);
        state.conditions.sort();
        state.missing_permissions.push(PermissionKind::Screen);
        state.missing_permissions.sort();
    }
    state
}

enum Command {
    LockSessions(mpsc::Sender<Result<(), LinuxError>>),
    HoldAwake(bool),
}

#[derive(Debug)]
struct Logind {
    commands: UnboundedSender<Command>,
}

impl Logind {
    fn start() -> Option<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let (commands, inbox) = tokio::sync::mpsc::unbounded_channel();
        std::thread::Builder::new()
            .name("openremote-logind".to_owned())
            .spawn(move || runtime.block_on(serve(inbox)))
            .ok()?;
        Some(Self { commands })
    }
}

impl std::fmt::Debug for Command {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LockSessions(_) => formatter.write_str("LockSessions"),
            Self::HoldAwake(on) => formatter.debug_tuple("HoldAwake").field(on).finish(),
        }
    }
}

async fn serve(mut inbox: UnboundedReceiver<Command>) {
    let mut bus: Option<Connection> = None;
    let mut inhibitor: Option<OwnedFd> = None;
    while let Some(command) = inbox.recv().await {
        match command {
            Command::LockSessions(reply) => {
                let _ = reply.send(lock(&mut bus).await);
            }
            Command::HoldAwake(true) if inhibitor.is_none() => {
                let body = (INHIBIT_WHAT, INHIBIT_WHO, INHIBIT_WHY, INHIBIT_MODE);
                match call_logind(&mut bus, LOGIND_PATH, LOGIND_MANAGER, "Inhibit", &body).await {
                    Ok(reply) => match reply.body().deserialize::<OwnedFd>() {
                        Ok(fd) => inhibitor = Some(fd),
                        Err(error) => tracing::warn!(%error, "logind gave no inhibitor descriptor"),
                    },
                    Err(error) => tracing::warn!(%error, "holding the machine awake failed"),
                }
            }
            Command::HoldAwake(true) => {}
            Command::HoldAwake(false) => inhibitor = None,
        }
    }
}

async fn lock(bus: &mut Option<Connection>) -> Result<(), LinuxError> {
    let reply = match active_session(bus).await {
        Some(id) => call_logind(bus, LOGIND_PATH, LOGIND_MANAGER, "LockSession", &(id.as_str(),)).await,
        None => call_logind(bus, LOGIND_PATH, LOGIND_MANAGER, "LockSessions", &()).await,
    };
    reply.map(|_| ())
}

async fn active_session(bus: &mut Option<Connection>) -> Option<String> {
    let seat = call_logind(bus, LOGIND_PATH, LOGIND_MANAGER, "GetSeat", &(SEAT,))
        .await
        .ok()?;
    let path: OwnedObjectPath = seat.body().deserialize().ok()?;
    let property = call_logind(
        bus,
        path.as_str(),
        PROPERTIES,
        "Get",
        &(SEAT_INTERFACE, "ActiveSession"),
    )
    .await
    .ok()?;
    let value: OwnedVariant = property.body().deserialize().ok()?;
    let (id, _path): (String, OwnedObjectPath) = value.try_into().ok()?;
    (!id.is_empty()).then_some(id)
}

async fn call_logind<B>(
    bus: &mut Option<Connection>,
    path: &str,
    interface: &'static str,
    method: &'static str,
    body: &B,
) -> Result<zbus::Message, LinuxError>
where
    B: serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    let connection = if let Some(connection) = bus {
        connection.clone()
    } else {
        let connection = Connection::system()
            .await
            .map_err(|error| LinuxError::failed("connecting to the system bus", error))?;
        *bus = Some(connection.clone());
        connection
    };
    connection
        .call_method(Some(LOGIND_DESTINATION), path, Some(interface), method, body)
        .await
        .map_err(|error| LinuxError::failed("calling logind", error))
}

#[derive(Debug)]
pub(crate) struct SystemMode {
    facts: SystemFacts,
    logind: Option<Logind>,
}

impl SystemMode {
    pub(crate) fn new(facts: SystemFacts) -> Self {
        Self {
            facts,
            logind: Logind::start(),
        }
    }

    fn send(&self, command: Command) -> Result<(), CallError> {
        let logind = self.logind.as_ref().ok_or(CallError::Disconnected)?;
        logind.commands.send(command).map_err(|_| CallError::Disconnected)
    }
}

impl SystemBackend for SystemMode {
    fn state(&self) -> SystemState {
        state(self.facts)
    }

    fn watch(&mut self, _sink: Box<dyn SystemSink>) {}

    fn lock_screen(&mut self) -> Result<(), CallError> {
        let (reply, answer) = mpsc::channel();
        self.send(Command::LockSessions(reply))?;
        match answer.recv_timeout(LOCK_TIMEOUT) {
            Ok(result) => result.map_err(CallError::from),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(CallError::TimedOut),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(CallError::Disconnected),
        }
    }

    fn hold_awake(&mut self, on: bool) {
        if self.send(Command::HoldAwake(on)).is_err() {
            tracing::warn!("logind is not reachable, the machine may fall asleep");
        }
    }

    fn set_indicator(&mut self, _indicator: Option<IndicatorInfo>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: SystemFacts = SystemFacts {
        screen_granted: true,
        input_granted: true,
    };

    #[test]
    fn a_ready_system_mode_host_has_no_conditions_and_no_secure_desktop() {
        assert_eq!(state(READY), SystemState::default());
    }

    #[test]
    fn a_locked_login_screen_is_not_a_problem_because_kms_sees_everything() {
        assert!(!state(READY).conditions.contains(&HostCondition::LockedUnviewable));
    }

    #[test]
    fn missing_uinput_access_is_a_missing_input_permission() {
        let missing = state(SystemFacts {
            input_granted: false,
            ..READY
        });
        assert_eq!(missing.conditions, vec![HostCondition::InputPermissionMissing]);
        assert_eq!(missing.missing_permissions, vec![PermissionKind::Input]);
    }

    #[test]
    fn missing_drm_access_is_a_missing_screen_permission() {
        let missing = state(SystemFacts {
            screen_granted: false,
            ..READY
        });
        assert_eq!(missing.conditions, vec![HostCondition::ScreenPermissionMissing]);
        assert_eq!(missing.missing_permissions, vec![PermissionKind::Screen]);
    }

    #[test]
    fn both_permissions_missing_are_listed_in_order() {
        let missing = state(SystemFacts {
            screen_granted: false,
            input_granted: false,
        });
        assert_eq!(
            missing.conditions,
            vec![
                HostCondition::ScreenPermissionMissing,
                HostCondition::InputPermissionMissing
            ]
        );
        assert_eq!(
            missing.missing_permissions,
            vec![PermissionKind::Screen, PermissionKind::Input]
        );
    }

    #[test]
    #[ignore = "needs systemd-logind on the system bus and permission to lock sessions"]
    fn locking_and_holding_awake_reach_logind() {
        let mut system = SystemMode::new(READY);
        system.hold_awake(true);
        system.hold_awake(false);
        assert_eq!(system.lock_screen(), Ok(()));
    }
}
