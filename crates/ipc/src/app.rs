use openremote_proto::ipc::{AppMessage, HostdMessage, app_message, hostd_message};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::{
    channel::{Channel, Inbound},
    error::IpcError,
    transport::IpcTransport,
};

#[derive(Debug, Clone)]
pub struct Client {
    channel: Channel<AppMessage, HostdMessage>,
}

#[derive(Debug)]
pub struct Events {
    inbound: Inbound<HostdMessage>,
}

impl Client {
    pub fn open<S>(stream: S) -> (Self, Events)
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (channel, inbound) = Channel::open(stream);
        (Self { channel }, Events { inbound })
    }

    pub async fn connect<T: IpcTransport>(transport: &T) -> Result<(Self, Events), IpcError> {
        Ok(Self::open(transport.connect().await?))
    }

    pub async fn request(&self, request: app_message::Msg) -> Result<hostd_message::Msg, IpcError> {
        let reply = self
            .channel
            .request(AppMessage {
                request_id: 0,
                msg: Some(request),
            })
            .await?;
        reply.msg.ok_or(IpcError::EmptyReply)
    }
}

impl Events {
    pub async fn next(&mut self) -> Option<hostd_message::Msg> {
        while let Ok(incoming) = self.inbound.next().await {
            if let Some(event) = incoming.into_message().msg {
                return Some(event);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use openremote_proto::{
        frame::{FrameError, MAX_MESSAGE},
        ipc::{DecideApproval, Diagnostics, GetDiagnostics, HostStatus, Subscribe},
    };
    use tokio::io::duplex;

    use super::*;
    use crate::testing::{FakeTransport, RawPeer, Verdicts, diagnostics, done, status};

    fn open() -> (Client, Events, RawPeer) {
        let (near, far) = duplex(64);
        let (client, events) = Client::open(near);
        (client, events, RawPeer::new(far))
    }

    fn get_diagnostics() -> app_message::Msg {
        app_message::Msg::GetDiagnostics(GetDiagnostics {})
    }

    #[tokio::test]
    async fn replies_are_matched_to_their_requests_even_out_of_order() {
        let (client, _events, mut daemon) = open();
        let first = tokio::spawn({
            let client = client.clone();
            async move { client.request(get_diagnostics()).await }
        });
        let second = tokio::spawn({
            let client = client.clone();
            async move { client.request(app_message::Msg::Subscribe(Subscribe {})).await }
        });
        let one: AppMessage = daemon.read().await;
        let two: AppMessage = daemon.read().await;
        assert_ne!(one.request_id, 0);
        assert_ne!(two.request_id, 0);
        assert_ne!(one.request_id, two.request_id);
        for request in [&two, &one] {
            let text = format!("{:?}", request.msg);
            daemon
                .write(&HostdMessage {
                    request_id: request.request_id,
                    msg: Some(diagnostics(&text)),
                })
                .await;
        }
        let replies = [first.await.unwrap(), second.await.unwrap()];
        let texts: Vec<String> = replies
            .into_iter()
            .map(|reply| match reply {
                Ok(hostd_message::Msg::Diagnostics(Diagnostics { text })) => text,
                other => format!("{other:?}"),
            })
            .collect();
        let expected: Vec<String> = [&one, &two]
            .iter()
            .map(|request| format!("{:?}", request.msg))
            .collect();
        assert_eq!(texts, expected);
    }

    #[tokio::test]
    async fn unsolicited_messages_arrive_as_events_and_strays_are_ignored() {
        let (client, mut events, mut daemon) = open();
        let pending = tokio::spawn(async move { client.request(get_diagnostics()).await });
        let request: AppMessage = daemon.read().await;
        daemon
            .write(&HostdMessage {
                request_id: 0,
                msg: Some(status(true)),
            })
            .await;
        daemon
            .write(&HostdMessage {
                request_id: request.request_id + 100,
                msg: Some(diagnostics("stray")),
            })
            .await;
        daemon
            .write(&HostdMessage {
                request_id: 0,
                msg: None,
            })
            .await;
        daemon
            .write(&HostdMessage {
                request_id: request.request_id,
                msg: Some(diagnostics("answer")),
            })
            .await;
        daemon
            .write(&HostdMessage {
                request_id: 0,
                msg: Some(status(false)),
            })
            .await;
        assert_eq!(pending.await.unwrap(), Ok(diagnostics("answer")));
        assert_eq!(events.next().await, Some(status(true)));
        assert_eq!(events.next().await, Some(status(false)));
    }

    #[tokio::test]
    async fn a_reply_without_a_message_is_an_empty_reply() {
        let (client, _events, mut daemon) = open();
        let pending = tokio::spawn(async move { client.request(get_diagnostics()).await });
        let request: AppMessage = daemon.read().await;
        daemon
            .write(&HostdMessage {
                request_id: request.request_id,
                msg: None,
            })
            .await;
        assert_eq!(pending.await.unwrap(), Err(IpcError::EmptyReply));
    }

    #[tokio::test]
    async fn pending_requests_fail_when_the_daemon_closes() {
        let (client, mut events, mut daemon) = open();
        let pending = tokio::spawn({
            let client = client.clone();
            async move { client.request(get_diagnostics()).await }
        });
        let _: AppMessage = daemon.read().await;
        drop(daemon);
        assert_eq!(pending.await.unwrap(), Err(IpcError::Closed));
        assert_eq!(events.next().await, None);
        assert_eq!(client.request(get_diagnostics()).await, Err(IpcError::Closed));
    }

    #[tokio::test]
    async fn an_oversize_frame_from_the_daemon_ends_the_connection() {
        let (client, mut events, mut daemon) = open();
        let pending = tokio::spawn({
            let client = client.clone();
            async move { client.request(get_diagnostics()).await }
        });
        let _: AppMessage = daemon.read().await;
        daemon.write_length_prefix(MAX_MESSAGE + 1).await;
        let too_large = IpcError::Frame(FrameError::TooLarge(MAX_MESSAGE + 1));
        assert_eq!(pending.await.unwrap(), Err(too_large.clone()));
        assert_eq!(events.next().await, None);
        assert_eq!(client.request(get_diagnostics()).await, Err(too_large));
    }

    #[tokio::test]
    async fn an_oversize_request_fails_locally_and_leaves_the_connection_usable() {
        let (client, _events, mut daemon) = open();
        let huge = app_message::Msg::DecideApproval(DecideApproval {
            key_sha256: vec![0; MAX_MESSAGE].into(),
            approve: true,
        });
        assert!(matches!(
            client.request(huge).await,
            Err(IpcError::Frame(FrameError::TooLarge(_)))
        ));
        let pending = tokio::spawn(async move { client.request(get_diagnostics()).await });
        let request: AppMessage = daemon.read().await;
        daemon
            .write(&HostdMessage {
                request_id: request.request_id,
                msg: Some(done()),
            })
            .await;
        assert_eq!(pending.await.unwrap(), Ok(done()));
    }

    #[tokio::test]
    async fn dropping_the_client_closes_the_connection() {
        let (client, events, mut daemon) = open();
        drop((client, events));
        assert!(daemon.closed().await);
    }

    #[tokio::test]
    async fn the_client_connects_through_the_transport() {
        let transport = FakeTransport::new(Verdicts::everything());
        let (client, _events) = Client::connect(&transport).await.unwrap();
        let mut daemon = RawPeer::new(transport.far_end());
        let pending = tokio::spawn(async move { client.request(get_diagnostics()).await });
        let request: AppMessage = daemon.read().await;
        daemon
            .write(&HostdMessage {
                request_id: request.request_id,
                msg: Some(status(true)),
            })
            .await;
        assert_eq!(
            pending.await.unwrap(),
            Ok(hostd_message::Msg::Status(HostStatus {
                enabled: true,
                ..Default::default()
            }))
        );
    }
}
