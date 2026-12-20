#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::{Future, pending, ready};
use std::io;
use std::time::Duration;

use openremote_app::{HostConnection, HostConnector, HostControlError, IpcHost};
use openremote_ipc::{Access, Caller, Connection, IpcListener, IpcTransport, Refusal};
use openremote_proto::ipc::{
    Done, FailedReason, HostStatus, SetEnabled, Subscribe, app_message, hostd_message,
};
use parking_lot::Mutex;
use tokio::io::{DuplexStream, duplex};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(10);

struct Pipe(Mutex<Option<DuplexStream>>);

struct NoListener;

impl IpcListener for NoListener {
    type Stream = DuplexStream;
    type Caller = Console;

    fn accept(&mut self) -> impl Future<Output = io::Result<(DuplexStream, Console)>> + Send {
        pending()
    }
}

impl IpcTransport for Pipe {
    type Stream = DuplexStream;
    type Listener = NoListener;

    fn listen(&self) -> impl Future<Output = io::Result<NoListener>> + Send {
        ready(Ok(NoListener))
    }

    fn connect(&self) -> impl Future<Output = io::Result<DuplexStream>> + Send {
        ready(
            self.0
                .lock()
                .take()
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound)),
        )
    }
}

#[derive(Clone, Copy)]
struct Console {
    observe: bool,
    manage: bool,
}

impl Caller for Console {
    fn authorize(&self, access: Access) -> impl Future<Output = Result<(), Refusal>> + Send {
        let allowed = match access {
            Access::Observe => self.observe,
            Access::Manage => self.manage,
        };
        ready(if allowed {
            Ok(())
        } else {
            Err(Refusal::NotConsoleSession)
        })
    }
}

fn status(enabled: bool) -> HostStatus {
    HostStatus {
        enabled,
        ..HostStatus::default()
    }
}

fn answer(request: &app_message::Msg) -> hostd_message::Msg {
    match request {
        app_message::Msg::Subscribe(_) => hostd_message::Msg::Status(status(false)),
        _ => hostd_message::Msg::Done(Done {}),
    }
}

fn daemon(
    caller: Console,
) -> (
    IpcHost<Pipe>,
    openremote_ipc::Notifier,
    tokio::task::JoinHandle<()>,
) {
    let (app, daemon) = duplex(1 << 16);
    let connection = Connection::open(daemon, caller);
    let notifier = connection.notifier();
    let serving = tokio::spawn(async move {
        let _ = connection.serve(|request| ready(answer(&request))).await;
    });
    (IpcHost::new(Pipe(Mutex::new(Some(app)))), notifier, serving)
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    timeout(WAIT, future).await.expect("the daemon answered in time")
}

const EVERYONE: Console = Console {
    observe: true,
    manage: true,
};

#[tokio::test]
async fn an_ipc_host_subscribes_first_and_then_forwards_every_status_the_daemon_sends() {
    let (host, notifier, _serving) = daemon(EVERYONE);
    let HostConnection {
        control,
        mut statuses,
    } = within(host.connect()).await.unwrap();
    assert_eq!(within(statuses.recv()).await, Some(status(false)));
    notifier.notify(hostd_message::Msg::Status(status(true))).unwrap();
    assert_eq!(within(statuses.recv()).await, Some(status(true)));
    let reply = within(control.request(app_message::Msg::SetEnabled(SetEnabled { enabled: true }))).await;
    assert_eq!(reply.unwrap(), hostd_message::Msg::Done(Done {}));
}

#[tokio::test]
async fn a_caller_that_may_only_look_gets_its_changes_refused() {
    let (host, _notifier, _serving) = daemon(Console {
        observe: true,
        manage: false,
    });
    let connection = within(host.connect()).await.unwrap();
    let reply = within(
        connection
            .control
            .request(app_message::Msg::SetEnabled(SetEnabled { enabled: true })),
    )
    .await
    .unwrap();
    assert!(matches!(
        reply,
        hostd_message::Msg::Failed(failed) if failed.reason == i32::from(FailedReason::NotConsoleSession)
    ));
}

#[tokio::test]
async fn a_daemon_that_will_not_be_watched_is_refused() {
    let (host, _notifier, _serving) = daemon(Console {
        observe: false,
        manage: false,
    });
    let Err(HostControlError::Refused(reply)) = within(host.connect()).await else {
        panic!("the subscription must be refused");
    };
    assert!(matches!(
        *reply,
        hostd_message::Msg::Failed(failed) if failed.reason == i32::from(FailedReason::NotConsoleSession)
    ));
}

#[tokio::test]
async fn a_daemon_that_is_not_running_is_unreachable() {
    let host = IpcHost::new(Pipe(Mutex::new(None)));
    assert!(matches!(
        within(host.connect()).await,
        Err(HostControlError::Unreachable(error)) if error.kind() == io::ErrorKind::NotFound
    ));
}

#[tokio::test]
async fn when_the_daemon_goes_away_the_statuses_end_and_requests_fail() {
    let (host, notifier, serving) = daemon(EVERYONE);
    let HostConnection {
        control,
        mut statuses,
    } = within(host.connect()).await.unwrap();
    within(statuses.recv()).await;
    serving.abort();
    let _ = serving.await;
    drop(notifier);
    assert_eq!(within(statuses.recv()).await, None);
    let reply = within(control.request(app_message::Msg::Subscribe(Subscribe {}))).await;
    assert!(matches!(reply, Err(HostControlError::Ipc(_))), "{reply:?}");
    within(control.shutdown()).await;
}
