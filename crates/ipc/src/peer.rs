use std::future::Future;

use bytes::Bytes;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::{
    channel::{Channel, Inbound},
    correlator::Incoming,
    envelope::Packet,
    error::{IpcError, ended},
};

#[derive(Debug, Clone)]
pub struct Peer {
    channel: Channel<Packet, Packet>,
}

#[derive(Debug)]
pub struct PeerInbox {
    channel: Channel<Packet, Packet>,
    inbound: Inbound<Packet>,
}

impl Peer {
    pub fn open<S>(stream: S) -> (Self, PeerInbox)
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (channel, inbound) = Channel::open(stream);
        (
            Self {
                channel: channel.clone(),
            },
            PeerInbox { channel, inbound },
        )
    }

    pub async fn call(&self, body: Bytes) -> Result<Bytes, IpcError> {
        Ok(self.channel.request(Packet::new(body)).await?.into_body())
    }

    pub fn post(&self, body: Bytes) -> Result<(), IpcError> {
        self.channel.notify(Packet::new(body))
    }
}

impl PeerInbox {
    pub async fn serve<H, F>(mut self, mut handler: H) -> Result<(), IpcError>
    where
        H: FnMut(Bytes) -> F,
        F: Future<Output = Bytes>,
    {
        loop {
            match self.inbound.next().await {
                Ok(Incoming::Request { request_id, message }) => {
                    let reply = handler(message.into_body()).await;
                    self.channel.reply(request_id, Packet::new(reply))?;
                }
                Ok(Incoming::Notice(message)) => {
                    handler(message.into_body()).await;
                }
                Err(reason) => return ended(reason),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use openremote_proto::frame::FrameError;
    use tokio::{io::duplex, sync::mpsc};

    use super::*;
    use crate::envelope::PEER_FRAME_LIMIT;

    fn shouted(body: &Bytes) -> Bytes {
        Bytes::from(body.to_ascii_uppercase())
    }

    fn serve_shouting(inbox: PeerInbox, heard: mpsc::UnboundedSender<Bytes>) {
        tokio::spawn(inbox.serve(move |body| {
            heard.send(body.clone()).ok();
            async move { shouted(&body) }
        }));
    }

    #[tokio::test]
    async fn peers_call_each_other_in_both_directions_at_once() {
        let (near, far) = duplex(64);
        let (service, service_inbox) = Peer::open(near);
        let (agent, agent_inbox) = Peer::open(far);
        let (service_heard, _) = mpsc::unbounded_channel();
        let (agent_heard, _) = mpsc::unbounded_channel();
        serve_shouting(service_inbox, service_heard);
        serve_shouting(agent_inbox, agent_heard);
        let (down, up) = tokio::join!(
            service.call(Bytes::from_static(b"to the agent")),
            agent.call(Bytes::from_static(b"to the service")),
        );
        assert_eq!(down, Ok(Bytes::from_static(b"TO THE AGENT")));
        assert_eq!(up, Ok(Bytes::from_static(b"TO THE SERVICE")));
    }

    #[tokio::test]
    async fn posts_arrive_in_order_and_before_a_later_call() {
        let (near, far) = duplex(64);
        let (service, _service_inbox) = Peer::open(near);
        let (_agent, agent_inbox) = Peer::open(far);
        let (heard, mut hearing) = mpsc::unbounded_channel();
        serve_shouting(agent_inbox, heard);
        for body in [&b"one"[..], b"two", b"three"] {
            service.post(Bytes::from_static(body)).unwrap();
        }
        assert_eq!(
            service.call(Bytes::from_static(b"four")).await,
            Ok(Bytes::from_static(b"FOUR"))
        );
        let mut order = Vec::new();
        while let Ok(body) = hearing.try_recv() {
            order.push(body);
        }
        assert_eq!(order, [&b"one"[..], b"two", b"three", b"four"]);
    }

    #[tokio::test]
    async fn a_call_fails_when_the_other_side_hangs_up() {
        let (near, far) = duplex(64);
        let (service, _service_inbox) = Peer::open(near);
        let (agent, agent_inbox) = Peer::open(far);
        let pending = tokio::spawn({
            let service = service.clone();
            async move { service.call(Bytes::from_static(b"anyone?")).await }
        });
        drop((agent, agent_inbox));
        assert_eq!(pending.await.unwrap(), Err(IpcError::Closed));
        assert_eq!(service.post(Bytes::from_static(b"late")), Err(IpcError::Closed));
    }

    #[tokio::test]
    async fn bodies_up_to_the_peer_frame_limit_cross_and_larger_ones_are_refused() {
        let (near, far) = duplex(1 << 16);
        let (service, _service_inbox) = Peer::open(near);
        let (_agent, agent_inbox) = Peer::open(far);
        tokio::spawn(agent_inbox.serve(|body| async move { Bytes::from(body.len().to_string()) }));
        let largest = PEER_FRAME_LIMIT - 2;
        assert_eq!(
            service.call(Bytes::from(vec![7; largest])).await,
            Ok(Bytes::from(largest.to_string()))
        );
        assert_eq!(
            service.call(Bytes::from(vec![7; largest + 1])).await,
            Err(IpcError::Frame(FrameError::TooLarge(PEER_FRAME_LIMIT + 1)))
        );
    }

    #[tokio::test]
    async fn serving_ends_cleanly_when_the_peer_hangs_up() {
        let (near, far) = duplex(64);
        let (service, service_inbox) = Peer::open(near);
        let serving = tokio::spawn(service_inbox.serve(|body| async move { body }));
        drop(service);
        drop(Peer::open(far));
        assert_eq!(serving.await.unwrap(), Ok(()));
    }
}
