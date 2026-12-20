use std::{
    collections::HashMap,
    ffi::CString,
    fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

use nix::unistd::{Group, Uid, User, getgrouplist};
use openremote_ipc::{Access, Caller, IpcListener, IpcTransport, Refusal};
use tokio::net::{UnixListener, UnixStream};
use zbus::Variant;

use crate::{error::LinuxError, xdg::XdgDirs};

const USER_SOCKET: &str = "hostd.sock";
const SYSTEM_SOCKET: &str = "/run/openremote/system.sock";
const SYSTEM_UNIT: &str = "/usr/lib/systemd/system/openremote-system.service";
const READ_GROUP: &str = "openremote";
const MANAGE_ACTION: &str = "io.minocorp.openremote.manage";
const ALLOW_USER_INTERACTION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    User,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Allow,
    CheckGroup,
    AskPolkit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixSocketTransport {
    path: PathBuf,
    scope: Scope,
}

#[derive(Debug)]
pub struct UnixSocketListener {
    listener: UnixListener,
    scope: Scope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnixCaller {
    scope: Scope,
    uid: u32,
    pid: Option<i32>,
}

impl UnixSocketTransport {
    pub fn user() -> Result<Self, LinuxError> {
        let runtime = XdgDirs::from_env(|name| std::env::var(name).ok())
            .and_then(|dirs| dirs.runtime)
            .ok_or(LinuxError::Unavailable("XDG_RUNTIME_DIR"))?;
        Ok(Self {
            path: runtime.join(USER_SOCKET),
            scope: Scope::User,
        })
    }

    pub fn system() -> Self {
        Self {
            path: PathBuf::from(SYSTEM_SOCKET),
            scope: Scope::System,
        }
    }

    pub fn for_app() -> Result<Self, LinuxError> {
        if Path::new(SYSTEM_UNIT).exists() {
            Ok(Self::system())
        } else {
            Self::user()
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    async fn bind(&self) -> io::Result<UnixListener> {
        let dir = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(directory_mode(self.scope))
            .create(dir)?;
        if UnixStream::connect(&self.path).await.is_ok() {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let listener = UnixListener::bind(&self.path)?;
        fs::set_permissions(&self.path, fs::Permissions::from_mode(socket_mode(self.scope)))?;
        Ok(listener)
    }
}

const fn directory_mode(scope: Scope) -> u32 {
    match scope {
        Scope::User => 0o700,
        Scope::System => 0o755,
    }
}

const fn socket_mode(scope: Scope) -> u32 {
    match scope {
        Scope::User => 0o600,
        Scope::System => 0o666,
    }
}

const fn decide(scope: Scope, access: Access, uid: u32) -> Decision {
    match (scope, access) {
        (Scope::User, _) => Decision::Allow,
        (Scope::System, _) if uid == 0 => Decision::Allow,
        (Scope::System, Access::Observe) => Decision::CheckGroup,
        (Scope::System, Access::Manage) => Decision::AskPolkit,
    }
}

impl IpcTransport for UnixSocketTransport {
    type Stream = UnixStream;
    type Listener = UnixSocketListener;

    async fn listen(&self) -> io::Result<UnixSocketListener> {
        Ok(UnixSocketListener {
            listener: self.bind().await?,
            scope: self.scope,
        })
    }

    async fn connect(&self) -> io::Result<UnixStream> {
        UnixStream::connect(&self.path).await
    }
}

impl IpcListener for UnixSocketListener {
    type Stream = UnixStream;
    type Caller = UnixCaller;

    async fn accept(&mut self) -> io::Result<(UnixStream, UnixCaller)> {
        let (stream, _) = self.listener.accept().await?;
        let credentials = stream.peer_cred()?;
        let caller = UnixCaller {
            scope: self.scope,
            uid: credentials.uid(),
            pid: credentials.pid(),
        };
        Ok((stream, caller))
    }
}

impl Caller for UnixCaller {
    async fn authorize(&self, access: Access) -> Result<(), Refusal> {
        let allowed = match decide(self.scope, access, self.uid) {
            Decision::Allow => true,
            Decision::CheckGroup => in_read_group(self.uid),
            Decision::AskPolkit => match self.pid {
                Some(pid) => polkit_allows(pid, self.uid).await.unwrap_or_else(|error| {
                    tracing::warn!(%error, "polkit could not be asked");
                    false
                }),
                None => false,
            },
        };
        if allowed {
            Ok(())
        } else {
            Err(Refusal::NotAuthorized)
        }
    }
}

fn in_read_group(uid: u32) -> bool {
    let Ok(Some(user)) = User::from_uid(Uid::from_raw(uid)) else {
        return false;
    };
    let Ok(Some(group)) = Group::from_name(READ_GROUP) else {
        return false;
    };
    let Ok(name) = CString::new(user.name) else {
        return false;
    };
    getgrouplist(&name, user.gid).is_ok_and(|groups| groups.contains(&group.gid))
}

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
trait Authority {
    fn check_authorization(
        &self,
        subject: &(&str, HashMap<&str, Variant<'_>>),
        action_id: &str,
        details: HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, HashMap<String, String>)>;
}

async fn polkit_allows(pid: i32, uid: u32) -> Result<bool, LinuxError> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let start_time = process_start_time(&stat).ok_or(LinuxError::Unavailable("process start time"))?;
    let pid = u32::try_from(pid).map_err(|error| LinuxError::failed("caller pid", error))?;
    let uid = i32::try_from(uid).map_err(|error| LinuxError::failed("caller uid", error))?;
    let subject = (
        "unix-process",
        HashMap::from([
            ("pid", Variant::from(pid)),
            ("start-time", Variant::from(start_time)),
            ("uid", Variant::from(uid)),
        ]),
    );
    let connection = zbus::Connection::system()
        .await
        .map_err(|error| LinuxError::failed("system bus", error))?;
    let authority = AuthorityProxy::new(&connection)
        .await
        .map_err(|error| LinuxError::failed("polkit", error))?;
    let (authorized, _challenge, _details) = authority
        .check_authorization(
            &subject,
            MANAGE_ACTION,
            HashMap::new(),
            ALLOW_USER_INTERACTION,
            "",
        )
        .await
        .map_err(|error| LinuxError::failed("polkit", error))?;
    Ok(authorized)
}

fn process_start_time(stat: &str) -> Option<u64> {
    let (_, after_name) = stat.rsplit_once(')')?;
    after_name.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_service_trusts_its_owner_only_socket() {
        assert_eq!(decide(Scope::User, Access::Observe, 1000), Decision::Allow);
        assert_eq!(decide(Scope::User, Access::Manage, 1000), Decision::Allow);
        assert_eq!(socket_mode(Scope::User), 0o600);
        assert_eq!(directory_mode(Scope::User), 0o700);
    }

    #[test]
    fn the_system_service_lets_the_group_read_and_polkit_decide_changes() {
        assert_eq!(decide(Scope::System, Access::Observe, 1000), Decision::CheckGroup);
        assert_eq!(decide(Scope::System, Access::Manage, 1000), Decision::AskPolkit);
        assert_eq!(decide(Scope::System, Access::Manage, 0), Decision::Allow);
        assert_eq!(decide(Scope::System, Access::Observe, 0), Decision::Allow);
    }

    #[test]
    fn the_start_time_is_the_twenty_second_stat_field_even_with_spaces_in_the_name() {
        let stat = "4242 (my (odd) app) S 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 98765 1000 50";
        assert_eq!(process_start_time(stat), Some(98765));
        assert_eq!(process_start_time("garbage"), None);
    }

    #[test]
    fn sockets_live_where_the_spec_says() {
        assert_eq!(
            UnixSocketTransport::system().path(),
            Path::new("/run/openremote/system.sock")
        );
    }

    #[tokio::test]
    async fn a_listening_socket_is_owner_only_and_reports_the_peer_uid() {
        let dir = tempfile::tempdir().unwrap();
        let transport = UnixSocketTransport {
            path: dir.path().join("openremote/hostd.sock"),
            scope: Scope::User,
        };
        let mut listener = transport.listen().await.unwrap();
        let mode = fs::metadata(transport.path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let client = tokio::spawn({
            let transport = transport.clone();
            async move { transport.connect().await.unwrap() }
        });
        let (_stream, caller) = listener.accept().await.unwrap();
        client.await.unwrap();
        assert_eq!(caller.uid, Uid::current().as_raw());
        assert_eq!(caller.authorize(Access::Manage).await, Ok(()));
    }

    #[tokio::test]
    async fn a_second_listener_does_not_steal_a_live_socket() {
        let dir = tempfile::tempdir().unwrap();
        let transport = UnixSocketTransport {
            path: dir.path().join("hostd.sock"),
            scope: Scope::User,
        };
        let _first = transport.listen().await.unwrap();
        let second = transport.listen().await.unwrap_err();
        assert_eq!(second.kind(), io::ErrorKind::AddrInUse);
    }

    #[tokio::test]
    async fn a_stale_socket_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let transport = UnixSocketTransport {
            path: dir.path().join("hostd.sock"),
            scope: Scope::User,
        };
        drop(transport.listen().await.unwrap());
        assert!(transport.path().exists());
        transport.listen().await.unwrap();
    }
}
