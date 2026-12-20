use std::future::Future;

use openremote_proto::ipc::{AppMessage, Failed, FailedReason, HostdMessage, app_message, hostd_message};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::{
    channel::{Channel, Inbound},
    correlator::Incoming,
    error::{IpcError, ended},
    transport::{Access, Caller, IpcListener},
};

#[derive(Debug)]
pub struct Connection<C> {
    channel: Channel<HostdMessage, AppMessage>,
    inbound: Inbound<AppMessage>,
    caller: C,
}

#[derive(Debug, Clone)]
pub struct Notifier {
    channel: Channel<HostdMessage, AppMessage>,
}

impl<C: Caller> Connection<C> {
    pub fn open<S>(stream: S, caller: C) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (channel, inbound) = Channel::open(stream);
        Self {
            channel,
            inbound,
            caller,
        }
    }

    pub async fn accept<L: IpcListener<Caller = C>>(listener: &mut L) -> Result<Self, IpcError> {
        let (stream, caller) = listener.accept().await?;
        Ok(Self::open(stream, caller))
    }

    pub fn notifier(&self) -> Notifier {
        Notifier {
            channel: self.channel.clone(),
        }
    }

    pub async fn serve<H, F>(mut self, mut handler: H) -> Result<(), IpcError>
    where
        H: FnMut(app_message::Msg) -> F,
        F: Future<Output = hostd_message::Msg>,
    {
        loop {
            match self.inbound.next().await {
                Ok(Incoming::Request { request_id, message }) => {
                    let reply = answer(&self.caller, &mut handler, message.msg).await;
                    self.channel.reply(
                        request_id,
                        HostdMessage {
                            request_id,
                            msg: Some(reply),
                        },
                    )?;
                }
                Ok(Incoming::Notice(_)) => {}
                Err(reason) => return ended(reason),
            }
        }
    }
}

impl Notifier {
    pub fn notify(&self, event: hostd_message::Msg) -> Result<(), IpcError> {
        self.channel.notify(HostdMessage {
            request_id: 0,
            msg: Some(event),
        })
    }
}

async fn answer<C, H, F>(caller: &C, handler: &mut H, request: Option<app_message::Msg>) -> hostd_message::Msg
where
    C: Caller,
    H: FnMut(app_message::Msg) -> F,
    F: Future<Output = hostd_message::Msg>,
{
    let Some(request) = request else {
        return failed(FailedReason::Internal, "unrecognised request");
    };
    match caller.authorize(Access::of(&request)).await {
        Ok(()) => handler(request).await,
        Err(refusal) => failed(refusal.reason(), "the caller check refused this request"),
    }
}

fn failed(reason: FailedReason, detail: &str) -> hostd_message::Msg {
    hostd_message::Msg::Failed(Failed {
        reason: i32::from(reason),
        detail: detail.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use openremote_proto::ipc::{EndSession, GetDiagnostics, SetEnabled, Subscribe};
    use tokio::{io::duplex, task::JoinSet};

    use super::*;
    use crate::{
        app::Client,
        testing::{FakeTransport, RawPeer, Verdicts, diagnostics, done, status},
        transport::{IpcTransport, Refusal},
    };

    fn set_enabled(enabled: bool) -> app_message::Msg {
        app_message::Msg::SetEnabled(SetEnabled { enabled })
    }

    async fn echo(request: app_message::Msg) -> hostd_message::Msg {
        diagnostics(&format!("{request:?}"))
    }

    fn refused(reason: FailedReason) -> hostd_message::Msg {
        failed(reason, "the caller check refused this request")
    }

    #[tokio::test]
    async fn concurrent_requests_each_get_their_own_reply() {
        let (near, far) = duplex(64);
        let (client, _events) = Client::open(near);
        tokio::spawn(Connection::open(far, Verdicts::everything()).serve(echo));
        let mut requests = JoinSet::new();
        for index in 0..64 {
            let client = client.clone();
            let request = set_enabled(index % 2 == 0);
            requests.spawn(async move { (request.clone(), client.request(request).await) });
        }
        while let Some(joined) = requests.join_next().await {
            let (request, reply) = joined.unwrap();
            assert_eq!(reply, Ok(echo(request).await));
        }
    }

    #[tokio::test]
    async fn requests_the_caller_may_not_make_are_refused_without_reaching_the_handler() {
        let cases = [
            (Verdicts::everything(), set_enabled(true), None),
            (
                Verdicts::observe_only(Refusal::NotConsoleSession),
                set_enabled(true),
                Some(FailedReason::NotConsoleSession),
            ),
            (
                Verdicts::observe_only(Refusal::NotAuthorized),
                app_message::Msg::EndSession(EndSession {}),
                Some(FailedReason::NotAuthorized),
            ),
            (
                Verdicts::observe_only(Refusal::NotAuthorized),
                app_message::Msg::Subscribe(Subscribe {}),
                None,
            ),
            (
                Verdicts::nothing(Refusal::NotConsoleSession),
                app_message::Msg::GetDiagnostics(GetDiagnostics {}),
                Some(FailedReason::NotConsoleSession),
            ),
        ];
        for (verdicts, request, refusal) in cases {
            let (near, far) = duplex(64);
            let (client, _events) = Client::open(near);
            let handled = Arc::new(AtomicUsize::new(0));
            let counter = Arc::clone(&handled);
            tokio::spawn(Connection::open(far, verdicts).serve(move |request| {
                counter.fetch_add(1, Ordering::SeqCst);
                echo(request)
            }));
            let reply = client.request(request.clone()).await;
            if let Some(reason) = refusal {
                assert_eq!(reply, Ok(refused(reason)), "{request:?}");
                assert_eq!(handled.load(Ordering::SeqCst), 0, "{request:?}");
            } else {
                assert_eq!(reply, Ok(echo(request.clone()).await), "{request:?}");
                assert_eq!(handled.load(Ordering::SeqCst), 1, "{request:?}");
            }
        }
    }

    #[tokio::test]
    async fn a_request_this_daemon_cannot_read_is_answered_as_an_internal_failure() {
        let (near, far) = duplex(64);
        let mut app = RawPeer::new(near);
        tokio::spawn(Connection::open(far, Verdicts::everything()).serve(echo));
        app.write(&AppMessage {
            request_id: 5,
            msg: None,
        })
        .await;
        let reply: HostdMessage = app.read().await;
        assert_eq!(
            reply,
            HostdMessage {
                request_id: 5,
                msg: Some(failed(FailedReason::Internal, "unrecognised request"))
            }
        );
    }

    #[tokio::test]
    async fn a_request_without_an_id_gets_no_reply() {
        let (near, far) = duplex(64);
        let mut app = RawPeer::new(near);
        tokio::spawn(Connection::open(far, Verdicts::everything()).serve(echo));
        app.write(&AppMessage {
            request_id: 0,
            msg: Some(set_enabled(true)),
        })
        .await;
        app.write(&AppMessage {
            request_id: 8,
            msg: Some(set_enabled(false)),
        })
        .await;
        let reply: HostdMessage = app.read().await;
        assert_eq!(reply.request_id, 8);
    }

    #[tokio::test]
    async fn notifications_reach_the_app_until_it_goes_away() {
        let (near, far) = duplex(64);
        let (client, mut events) = Client::open(near);
        let connection = Connection::open(far, Verdicts::everything());
        let notifier = connection.notifier();
        let serving = tokio::spawn(connection.serve(echo));
        notifier.notify(status(true)).unwrap();
        assert_eq!(events.next().await, Some(status(true)));
        assert_eq!(
            client.request(app_message::Msg::Subscribe(Subscribe {})).await,
            Ok(echo(app_message::Msg::Subscribe(Subscribe {})).await)
        );
        drop((client, events));
        assert_eq!(serving.await.unwrap(), Ok(()));
        assert_eq!(notifier.notify(status(false)), Err(IpcError::Closed));
    }

    #[tokio::test]
    async fn serving_stops_with_the_error_that_broke_the_connection() {
        let (near, far) = duplex(64);
        let mut app = RawPeer::new(near);
        let serving = tokio::spawn(Connection::open(far, Verdicts::everything()).serve(echo));
        app.write_length_prefix(usize::MAX).await;
        assert!(matches!(serving.await.unwrap(), Err(IpcError::Frame(_))));
    }

    #[tokio::test]
    async fn a_connection_is_accepted_through_the_transport_with_its_caller() {
        let transport = FakeTransport::new(Verdicts::observe_only(Refusal::NotConsoleSession));
        let mut listener = transport.listen().await.unwrap();
        let (client, _events) = Client::connect(&transport).await.unwrap();
        let connection = Connection::accept(&mut listener).await.unwrap();
        tokio::spawn(connection.serve(|_| async { done() }));
        assert_eq!(
            client.request(app_message::Msg::Subscribe(Subscribe {})).await,
            Ok(done())
        );
        assert_eq!(
            client.request(set_enabled(false)).await,
            Ok(refused(FailedReason::NotConsoleSession))
        );
    }
}
