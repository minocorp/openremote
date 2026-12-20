use std::pin::pin;

use futures::{
    StreamExt,
    stream::{self, FuturesUnordered},
};
use openremote_host::{Runtime, StatusUpdates};
use openremote_ipc::{Caller, Connection, IpcError, IpcListener, Notifier};
use openremote_proto::ipc::{app_message, hostd_message};
use tokio::sync::mpsc;

pub(crate) async fn serve_app<L: IpcListener>(listener: L, host: &Runtime) -> IpcError {
    let arrivals = stream::unfold(listener, |mut listener| async move {
        let accepted = Connection::accept(&mut listener).await;
        Some((accepted, listener))
    });
    let mut arrivals = pin!(arrivals);
    let mut connections = FuturesUnordered::new();
    loop {
        tokio::select! {
            Some(accepted) = arrivals.next() => match accepted {
                Ok(connection) => connections.push(serve_connection(connection, host)),
                Err(error) => return error,
            },
            Some(()) = connections.next() => {}
        }
    }
}

async fn serve_connection<C: Caller>(connection: Connection<C>, host: &Runtime) {
    let notifier = connection.notifier();
    let (subscribe, subscriptions) = mpsc::unbounded_channel();
    let subscribe = &subscribe;
    let serving = connection.serve(move |request| answer(host, subscribe, request));
    tokio::select! {
        biased;
        served = serving => {
            if let Err(error) = served {
                tracing::debug!(%error, "an app connection ended");
            }
        }
        () = forward_status(subscriptions, notifier) => {}
    }
}

async fn answer(
    host: &Runtime,
    subscribe: &mpsc::UnboundedSender<StatusUpdates>,
    request: app_message::Msg,
) -> hostd_message::Msg {
    match host.serve_ipc(request).await {
        hostd_message::Msg::Status(_) => start_subscription(host, subscribe),
        reply => reply,
    }
}

fn start_subscription(
    host: &Runtime,
    subscribe: &mpsc::UnboundedSender<StatusUpdates>,
) -> hostd_message::Msg {
    let mut updates = host.subscribe();
    let snapshot = updates.snapshot();
    subscribe.send(updates).ok();
    hostd_message::Msg::Status(snapshot)
}

async fn forward_status(mut subscriptions: mpsc::UnboundedReceiver<StatusUpdates>, notifier: Notifier) {
    let Some(mut updates) = subscriptions.recv().await else {
        return;
    };
    loop {
        tokio::select! {
            biased;
            Some(newer) = subscriptions.recv() => updates = newer,
            status = updates.next() => {
                let Some(status) = status else {
                    return;
                };
                if notifier.notify(hostd_message::Msg::Status(status)).is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod fakes {
    use std::{future::ready, io};

    use openremote_ipc::{Access, Caller, IpcListener, Refusal};
    use tokio::{
        io::{DuplexStream, duplex},
        sync::mpsc,
    };

    #[derive(Debug, Clone, Copy)]
    pub(crate) enum Grant {
        Nothing,
        Observe,
        Manage,
    }

    impl Caller for Grant {
        fn authorize(&self, access: Access) -> impl Future<Output = Result<(), Refusal>> + Send {
            ready(match (self, access) {
                (Self::Manage, _) | (Self::Observe, Access::Observe) => Ok(()),
                (Self::Observe | Self::Nothing, _) => Err(Refusal::NotAuthorized),
            })
        }
    }

    pub(crate) type Door = mpsc::UnboundedSender<(DuplexStream, Grant)>;

    pub(crate) struct Doorway(mpsc::UnboundedReceiver<(DuplexStream, Grant)>);

    impl Doorway {
        pub(crate) fn open() -> (Door, Self) {
            let (door, arrivals) = mpsc::unbounded_channel();
            (door, Self(arrivals))
        }
    }

    impl IpcListener for Doorway {
        type Stream = DuplexStream;
        type Caller = Grant;

        async fn accept(&mut self) -> io::Result<(DuplexStream, Grant)> {
            self.0
                .recv()
                .await
                .ok_or_else(|| io::ErrorKind::ConnectionAborted.into())
        }
    }

    pub(crate) fn knock(door: &Door, grant: Grant) -> DuplexStream {
        let (near, far) = duplex(1 << 16);
        door.send((far, grant)).unwrap();
        near
    }
}

#[cfg(test)]
mod tests {
    use std::{future::ready, io, sync::Arc, time::Duration};

    use openremote_host::{HostPlatform, Reply, Request, SetupSteps, SystemNetwork};
    use openremote_ipc::{Access, Client, Events, Refusal};
    use openremote_media::CallError;
    use openremote_proto::{
        ipc::{
            Backend, Done, Failed, FailedReason, GetDiagnostics, HostStatus, SetEnabled, SetupStep, Subscribe,
        },
        wire::Os,
    };
    use openremote_store::testing::{DirPaths, MemorySecretStore};
    use openremote_tailnet::{ConnectFuture, LocalApiConnector};
    use openremote_testkit::{
        FakeAudio, FakeClipboard, FakeDisplays, FakeInput, FakeStream, FakeSystem, tokio_clock,
    };
    use tempfile::TempDir;
    use tokio::{io::duplex, sync::Notify, time::timeout};

    use super::{
        fakes::{Door, Doorway, Grant, knock},
        *,
    };

    const PATIENCE: Duration = Duration::from_secs(10);
    const HOST_CLOCK_START_US: u64 = 7_000_000_000;

    struct NoTailscale;

    impl LocalApiConnector for NoTailscale {
        fn connect(&self) -> ConnectFuture<'_> {
            Box::pin(ready(Err(io::ErrorKind::NotFound.into())))
        }
    }

    struct NoSetup;

    impl SetupSteps for NoSetup {
        fn run(&mut self, _step: SetupStep) -> Result<(), CallError> {
            Err(CallError::Unsupported)
        }
    }

    struct Bell(Arc<Notify>);

    impl Caller for Bell {
        fn authorize(&self, _access: Access) -> impl Future<Output = Result<(), Refusal>> + Send {
            self.0.notify_waiters();
            ready(Ok(()))
        }
    }

    struct Rig {
        host: Runtime,
        door: Door,
        _state: TempDir,
    }

    impl Rig {
        fn start() -> (Self, Doorway) {
            let state = tempfile::tempdir().unwrap();
            let host = Runtime::start(platform(&state)).unwrap();
            let (door, doorway) = Doorway::open();
            let rig = Self {
                host,
                door,
                _state: state,
            };
            (rig, doorway)
        }

        fn connect(&self, grant: Grant) -> (Client, Events) {
            Client::open(knock(&self.door, grant))
        }
    }

    #[derive(Debug, Clone, Copy)]
    struct Subscription {
        resubscribing: bool,
        racing_change: Option<bool>,
    }

    fn platform(state: &TempDir) -> HostPlatform {
        HostPlatform {
            stream: Box::new(FakeStream::default()),
            input: Box::new(FakeInput::default()),
            displays: Box::new(FakeDisplays::default()),
            audio: Box::new(FakeAudio::default()),
            clipboard: Box::new(FakeClipboard::default()),
            system: Box::new(FakeSystem::default()),
            setup: Box::new(NoSetup),
            local_api: Arc::new(NoTailscale),
            network: Arc::new(SystemNetwork),
            clock: tokio_clock(HOST_CLOCK_START_US),
            paths: Arc::new(DirPaths::new(state.path())),
            secrets: Arc::new(MemorySecretStore::default()),
            downloads: None,
            device_name: "Linux Box".to_owned(),
            device_os: Os::Linux,
            backend: Backend::LinuxX11,
            unsupported: None,
            app_version: "1.0.0".to_owned(),
        }
    }

    fn subscribe() -> app_message::Msg {
        app_message::Msg::Subscribe(Subscribe {})
    }

    fn set_enabled(enabled: bool) -> app_message::Msg {
        app_message::Msg::SetEnabled(SetEnabled { enabled })
    }

    fn done() -> hostd_message::Msg {
        hostd_message::Msg::Done(Done {})
    }

    fn refused() -> hostd_message::Msg {
        hostd_message::Msg::Failed(Failed {
            reason: FailedReason::NotAuthorized.into(),
            detail: "the caller check refused this request".to_owned(),
        })
    }

    fn status_of(reply: Result<hostd_message::Msg, IpcError>) -> HostStatus {
        match reply {
            Ok(hostd_message::Msg::Status(status)) => status,
            other => panic!("expected a status, got {other:?}"),
        }
    }

    async fn next_status(events: &mut Events) -> HostStatus {
        match timeout(PATIENCE, events.next()).await {
            Ok(Some(hostd_message::Msg::Status(status))) => status,
            other => panic!("expected a status event, got {other:?}"),
        }
    }

    async fn status_where(events: &mut Events, wanted: impl Fn(&HostStatus) -> bool) -> HostStatus {
        loop {
            let status = next_status(events).await;
            if wanted(&status) {
                return status;
            }
        }
    }

    async fn while_serving<T>(rig: &Rig, doorway: Doorway, body: impl Future<Output = T>) -> T {
        tokio::select! {
            error = serve_app(doorway, &rig.host) => panic!("serving stopped: {error}"),
            outcome = body => outcome,
        }
    }

    async fn while_connected<T>(
        connection: Connection<Bell>,
        host: &Runtime,
        body: impl Future<Output = T>,
    ) -> T {
        tokio::select! {
            biased;
            () = serve_connection(connection, host) => panic!("the app connection ended"),
            outcome = body => outcome,
        }
    }

    async fn statuses_heard(subscription: Subscription) -> (Vec<HostStatus>, HostStatus) {
        let (rig, _doorway) = Rig::start();
        let bell = Arc::new(Notify::new());
        let (near, far) = duplex(1 << 16);
        let (app, mut events) = Client::open(near);
        let connection = Connection::open(far, Bell(Arc::clone(&bell)));
        let heard = while_connected(connection, &rig.host, async {
            if subscription.resubscribing {
                status_of(app.request(subscribe()).await);
            }
            let racing = async {
                let rung = bell.notified();
                if let Some(enabled) = subscription.racing_change {
                    rung.await;
                    assert_eq!(rig.host.request(Request::SetEnabled(enabled)).await, Reply::Done);
                }
            };
            let (reply, ()) = tokio::join!(app.request(subscribe()), racing);
            let mut heard = vec![status_of(reply)];
            let flipped = !rig.host.status().enabled;
            assert_eq!(rig.host.request(Request::SetEnabled(flipped)).await, Reply::Done);
            while heard.last().is_none_or(|status| status.enabled != flipped) {
                heard.push(next_status(&mut events).await);
            }
            heard
        })
        .await;
        let settled = rig.host.status();
        rig.host.shutdown().await;
        (heard, settled)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_observer_reads_the_status_but_cannot_change_the_host() {
        let (rig, doorway) = Rig::start();
        let (observer, _events) = rig.connect(Grant::Observe);
        let (status, change) = while_serving(&rig, doorway, async {
            let status = status_of(observer.request(subscribe()).await);
            let change = observer.request(set_enabled(true)).await;
            (status, change)
        })
        .await;
        assert!(!status.enabled);
        assert_eq!(change, Ok(refused()));
        assert!(!rig.host.status().enabled);
        rig.host.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_subscriber_hears_the_changes_a_manager_makes() {
        let (rig, doorway) = Rig::start();
        let (observer, mut events) = rig.connect(Grant::Observe);
        let (manager, _manager_events) = rig.connect(Grant::Manage);
        let heard = while_serving(&rig, doorway, async {
            assert!(!status_of(observer.request(subscribe()).await).enabled);
            assert_eq!(manager.request(set_enabled(true)).await, Ok(done()));
            status_where(&mut events, |status| status.enabled).await
        })
        .await;
        assert!(heard.enabled);
        rig.host.shutdown().await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn each_subscription_hears_its_snapshot_then_every_later_change_exactly_once() {
        let cases = [
            Subscription {
                resubscribing: false,
                racing_change: None,
            },
            Subscription {
                resubscribing: false,
                racing_change: Some(true),
            },
            Subscription {
                resubscribing: true,
                racing_change: Some(true),
            },
        ];
        for subscription in cases {
            let (heard, settled) = statuses_heard(subscription).await;
            assert!(
                heard.windows(2).all(|pair| pair[0] != pair[1]),
                "{subscription:?} heard a status twice in a row: {heard:?}"
            );
            assert_eq!(heard.last(), Some(&settled), "{subscription:?}");
            if let Some(enabled) = subscription.racing_change {
                assert!(
                    heard.iter().any(|status| status.enabled == enabled),
                    "{subscription:?} lost the change that raced the subscription: {heard:?}"
                );
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_connection_that_never_subscribed_gets_replies_but_no_status_events() {
        let (rig, doorway) = Rig::start();
        let (manager, mut events) = rig.connect(Grant::Manage);
        let replies = while_serving(&rig, doorway, async {
            let changed = manager.request(set_enabled(true)).await;
            let diagnostics = manager
                .request(app_message::Msg::GetDiagnostics(GetDiagnostics {}))
                .await;
            (changed, diagnostics)
        })
        .await;
        assert_eq!(replies.0, Ok(done()));
        assert!(matches!(replies.1, Ok(hostd_message::Msg::Diagnostics(_))));
        assert_eq!(futures::FutureExt::now_or_never(events.next()), None);
        rig.host.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_caller_without_access_is_refused_even_the_status() {
        let (rig, doorway) = Rig::start();
        let (stranger, _events) = rig.connect(Grant::Nothing);
        let reply = while_serving(&rig, doorway, stranger.request(subscribe())).await;
        assert_eq!(reply, Ok(refused()));
        rig.host.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_app_that_leaves_does_not_disturb_the_others() {
        let (rig, doorway) = Rig::start();
        let (leaving, leaving_events) = rig.connect(Grant::Manage);
        let (staying, mut events) = rig.connect(Grant::Manage);
        let heard = while_serving(&rig, doorway, async {
            status_of(leaving.request(subscribe()).await);
            status_of(staying.request(subscribe()).await);
            drop((leaving, leaving_events));
            assert_eq!(staying.request(set_enabled(true)).await, Ok(done()));
            status_where(&mut events, |status| status.enabled).await
        })
        .await;
        assert!(heard.enabled);
        rig.host.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn serving_ends_with_the_error_that_stopped_accepting() {
        let (rig, doorway) = Rig::start();
        let Rig { host, door, _state } = rig;
        drop(door);
        let error = timeout(PATIENCE, serve_app(doorway, &host)).await.unwrap();
        assert_eq!(error, IpcError::Io(io::ErrorKind::ConnectionAborted));
        host.shutdown().await;
    }
}
