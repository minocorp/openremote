use std::fmt;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use openremote_auth::{Fingerprint, certificate_fingerprint};
use openremote_proto::{frame, wire};
use openremote_transport::{
    Alpn, Channel, Identity, MessageReceiver, MessageSender, Network, PinCheck, client_config, connect,
    endpoint, open_bi, peer_certificate,
};
use quinn::{Connection, Endpoint};

use crate::link::{ConnectFailure, pin_accepts};

const SEND_BPS: u64 = 200_000_000;
const VERSION_LIMIT: usize = 4_096;

#[derive(Clone)]
pub struct Connector {
    endpoint: Endpoint,
    identity: Arc<Identity>,
}

impl fmt::Debug for Connector {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Connector").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub(crate) struct Opened {
    pub(crate) connection: Connection,
    pub(crate) sender: MessageSender,
    pub(crate) receiver: MessageReceiver,
    pub(crate) fingerprint: Option<Fingerprint>,
}

impl Connector {
    pub fn new(endpoint: Endpoint, identity: Identity) -> Self {
        Self {
            endpoint,
            identity: Arc::new(identity),
        }
    }

    pub fn bind(network: &dyn Network, identity: Identity) -> io::Result<Self> {
        let endpoint = endpoint(network, SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)), None)?;
        Ok(Self::new(endpoint, identity))
    }

    async fn open(
        &self,
        address: SocketAddr,
        pin: Option<Fingerprint>,
        alpn: Alpn,
    ) -> Result<Connection, ConnectFailure> {
        let check: Arc<dyn PinCheck> = Arc::new(move |der: &[u8]| pin_accepts(pin, der));
        let config = client_config(&self.identity, check, alpn, SEND_BPS)
            .map_err(|error| ConnectFailure::Other(format!("tls-{error}")))?;
        connect(&self.endpoint, config, address)
            .await
            .map_err(|error| ConnectFailure::from(&error))
    }

    pub(crate) async fn open_control(
        &self,
        address: SocketAddr,
        pin: Option<Fingerprint>,
    ) -> Result<Opened, ConnectFailure> {
        let connection = self.open(address, pin, Alpn::CURRENT).await?;
        let (sender, receiver) = open_bi(&connection, Channel::Control)
            .await
            .map_err(|_| ConnectFailure::TimedOut)?;
        let fingerprint = peer_certificate(&connection).and_then(|der| certificate_fingerprint(&der).ok());
        Ok(Opened {
            connection,
            sender,
            receiver,
            fingerprint,
        })
    }

    pub(crate) async fn version(
        &self,
        address: SocketAddr,
        pin: Option<Fingerprint>,
    ) -> Option<wire::VersionInfo> {
        let connection = self.open(address, pin, Alpn::Version).await.ok()?;
        let read = async {
            let mut stream = connection.accept_uni().await.ok()?;
            stream.read_to_end(VERSION_LIMIT).await.ok()
        };
        let bytes = read.await;
        connection.close(0_u32.into(), b"");
        let mut decoder = frame::Decoder::new();
        decoder.push(&bytes?);
        decoder.message().ok().flatten()
    }
}
