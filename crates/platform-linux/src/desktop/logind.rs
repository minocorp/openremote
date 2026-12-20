use std::os::fd::OwnedFd;

use futures::StreamExt;

use crate::error::LinuxError;

const AUTO_SESSION: &str = "/org/freedesktop/login1/session/auto";
const INHIBIT_WHAT: &str = "idle:sleep";
const INHIBIT_WHO: &str = "OpenRemote";
const INHIBIT_WHY: &str = "A remote session is active";
const INHIBIT_MODE: &str = "block";

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Manager {
    fn get_session(&self, session_id: &str) -> zbus::Result<zbus::OwnedObjectPath>;
    fn lock_session(&self, session_id: &str) -> zbus::Result<()>;
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<zbus::OwnedFd>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn locked_hint(&self) -> zbus::Result<bool>;
}

fn failed(what: &'static str) -> impl FnOnce(zbus::Error) -> LinuxError {
    move |error| LinuxError::failed(what, error)
}

async fn system_bus() -> Result<zbus::Connection, LinuxError> {
    zbus::Connection::system().await.map_err(failed("system bus"))
}

async fn own_session_id(connection: &zbus::Connection) -> Result<String, LinuxError> {
    SessionProxy::builder(connection)
        .path(AUTO_SESSION)
        .build()
        .await
        .map_err(failed("logind session"))?
        .id()
        .await
        .map_err(failed("logind session id"))
}

pub(crate) async fn lock_own_session() -> Result<(), LinuxError> {
    let connection = system_bus().await?;
    let id = own_session_id(&connection).await?;
    ManagerProxy::new(&connection)
        .await
        .map_err(failed("logind"))?
        .lock_session(&id)
        .await
        .map_err(failed("logind LockSession"))
}

pub(crate) async fn inhibit_idle_and_sleep() -> Result<OwnedFd, LinuxError> {
    let connection = system_bus().await?;
    let fd = ManagerProxy::new(&connection)
        .await
        .map_err(failed("logind"))?
        .inhibit(INHIBIT_WHAT, INHIBIT_WHO, INHIBIT_WHY, INHIBIT_MODE)
        .await
        .map_err(failed("logind Inhibit"))?;
    Ok(fd.into())
}

pub(crate) async fn watch_lock(changed: impl Fn(bool) + Send + 'static) -> Result<(), LinuxError> {
    let connection = system_bus().await?;
    let id = own_session_id(&connection).await?;
    let path = ManagerProxy::new(&connection)
        .await
        .map_err(failed("logind"))?
        .get_session(&id)
        .await
        .map_err(failed("logind GetSession"))?;
    let session = SessionProxy::builder(&connection)
        .path(path)
        .build()
        .await
        .map_err(failed("logind session"))?;
    changed(session.locked_hint().await.map_err(failed("LockedHint"))?);
    let mut updates = session.receive_locked_hint_changed().await;
    while let Some(update) = updates.next().await {
        if let Ok(locked) = update.get().await {
            changed(locked);
        }
    }
    Ok(())
}
