use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use quinn::{
    ClientConfig, Connecting, Connection, ConnectionError, Endpoint, EndpointConfig, IdleTimeout,
    ServerConfig, TransportConfig, TransportErrorCode, VarInt,
};

use crate::cc::PerConnection;
use crate::tls::{self, Identity, PinCheck, ServerTls, TlsError};

pub const MAJOR: u32 = 1;
pub const ACCEPTED_MAJORS: &[u32] = &[MAJOR];
const UDP_PAYLOAD: u16 = 1232;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
const SESSION_PREFIX: &[u8] = b"openremote/";
const VERSION_ALPN: &[u8] = b"openremote-version";
const IDLE_TIMEOUT_MS: u32 = 10_000;
const KEEP_ALIVE: Duration = Duration::from_secs(2);
const DATAGRAM_SEND_BUFFER: usize = 256 * 1024;
const SERVER_NAME: &str = "host.openremote.invalid";
const ACCESS_DENIED: u8 = 49;
const NO_APPLICATION_PROTOCOL: u8 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Alpn {
    Session(u32),
    Version,
}

impl Alpn {
    pub const CURRENT: Self = Self::Session(MAJOR);

    fn to_bytes(self) -> Vec<u8> {
        match self {
            Self::Session(major) => [SESSION_PREFIX, major.to_string().as_bytes()].concat(),
            Self::Version => VERSION_ALPN.to_vec(),
        }
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes == VERSION_ALPN {
            return Some(Self::Version);
        }
        let digits = std::str::from_utf8(bytes.strip_prefix(SESSION_PREFIX)?).ok()?;
        let major = digits
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| digits.parse().ok())
            .flatten()?;
        let alpn = Self::Session(major);
        (alpn.to_bytes() == bytes).then_some(alpn)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("could not start connecting: {0}")]
    Start(#[from] quinn::ConnectError),
    #[error("the handshake did not finish within 3 seconds")]
    TimedOut,
    #[error("the peer speaks a different protocol major version")]
    AlpnMismatch,
    #[error("the host key does not match the pin")]
    PinRejected,
    #[error("connection failed: {0}")]
    Connection(ConnectionError),
}

impl From<ConnectionError> for ConnectError {
    fn from(error: ConnectionError) -> Self {
        let code = match &error {
            ConnectionError::TransportError(transport) => Some(transport.code),
            ConnectionError::ConnectionClosed(close) => Some(close.error_code),
            _ => None,
        };
        if code == Some(TransportErrorCode::crypto(NO_APPLICATION_PROTOCOL)) {
            Self::AlpnMismatch
        } else if code == Some(TransportErrorCode::crypto(ACCESS_DENIED)) {
            Self::PinRejected
        } else {
            Self::Connection(error)
        }
    }
}

pub fn server_tls(identity: &Identity) -> Result<ServerTls, TlsError> {
    let protocols = ACCEPTED_MAJORS
        .iter()
        .map(|&major| Alpn::Session(major))
        .chain([Alpn::Version]);
    ServerTls::new(identity, protocols.map(Alpn::to_bytes).collect())
}

pub fn server_config(tls: &ServerTls, start_bps: u64) -> ServerConfig {
    let mut config = ServerConfig::with_crypto(tls.crypto());
    config
        .transport_config(Arc::new(transport_config(start_bps)))
        .migration(false);
    config
}

pub fn client_config(
    identity: &Identity,
    pin: Arc<dyn PinCheck>,
    alpn: Alpn,
    start_bps: u64,
) -> Result<ClientConfig, TlsError> {
    let mut config = ClientConfig::new(Arc::new(tls::client_crypto(identity, pin, alpn.to_bytes())?));
    config.transport_config(Arc::new(transport_config(start_bps)));
    Ok(config)
}

pub fn endpoint_config(rng_seed: Option<[u8; 32]>) -> EndpointConfig {
    let mut config = EndpointConfig::default();
    config.rng_seed(rng_seed);
    config
}

pub fn negotiated_alpn(connection: &Connection) -> Option<Alpn> {
    let data = connection
        .handshake_data()?
        .downcast::<quinn::crypto::rustls::HandshakeData>()
        .ok()?;
    Alpn::parse(&data.protocol?)
}

pub async fn connect(
    endpoint: &Endpoint,
    config: ClientConfig,
    address: SocketAddr,
) -> Result<Connection, ConnectError> {
    handshake(endpoint.connect_with(config, address, SERVER_NAME)?).await
}

pub async fn handshake(connecting: Connecting) -> Result<Connection, ConnectError> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, connecting)
        .await
        .map_err(|_| ConnectError::TimedOut)?
        .map_err(ConnectError::from)
}

fn transport_config(start_bps: u64) -> TransportConfig {
    let mut config = TransportConfig::default();
    config
        .initial_mtu(UDP_PAYLOAD)
        .min_mtu(UDP_PAYLOAD)
        .mtu_discovery_config(None)
        .max_idle_timeout(Some(IdleTimeout::from(VarInt::from_u32(IDLE_TIMEOUT_MS))))
        .keep_alive_interval(Some(KEEP_ALIVE))
        .datagram_send_buffer_size(DATAGRAM_SEND_BUFFER)
        .congestion_controller_factory(Arc::new(PerConnection::new(start_bps)));
    config
}

#[cfg(test)]
mod tests {
    use quinn::ConnectionClose;

    use super::*;

    #[test]
    fn alpn_strings_follow_the_spec() {
        assert_eq!(Alpn::CURRENT.to_bytes(), b"openremote/1");
        assert_eq!(Alpn::Version.to_bytes(), b"openremote-version");
        assert_eq!(Alpn::Session(12).to_bytes(), b"openremote/12");
    }

    #[test]
    fn alpn_parsing_accepts_only_canonical_spellings() {
        assert_eq!(Alpn::parse(b"openremote/1"), Some(Alpn::Session(1)));
        assert_eq!(Alpn::parse(b"openremote/40"), Some(Alpn::Session(40)));
        assert_eq!(Alpn::parse(b"openremote-version"), Some(Alpn::Version));
        for bad in [
            &b"openremote/"[..],
            b"openremote/01",
            b"openremote/+1",
            b"openremote/x",
            b"h3",
            b"openremote/99999999999",
        ] {
            assert_eq!(Alpn::parse(bad), None, "{}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn accepted_majors_are_the_current_one_and_at_most_the_previous_one() {
        assert!(ACCEPTED_MAJORS.contains(&MAJOR));
        assert!(
            ACCEPTED_MAJORS
                .iter()
                .all(|&major| major == MAJOR || major + 1 == MAJOR)
        );
    }

    #[test]
    fn handshake_failures_are_classified_by_their_tls_alert() {
        let closed = |alert: u8| {
            ConnectError::from(ConnectionError::ConnectionClosed(ConnectionClose {
                error_code: TransportErrorCode::crypto(alert),
                frame_type: None,
                reason: bytes::Bytes::new(),
            }))
        };
        assert!(matches!(
            closed(NO_APPLICATION_PROTOCOL),
            ConnectError::AlpnMismatch
        ));
        assert!(matches!(closed(ACCESS_DENIED), ConnectError::PinRejected));
        assert!(matches!(closed(42), ConnectError::Connection(_)));
        assert!(matches!(
            ConnectError::from(ConnectionError::TimedOut),
            ConnectError::Connection(_)
        ));
    }

    #[test]
    fn the_endpoint_takes_an_optional_rng_seed() {
        let seeded = format!("{:?}", endpoint_config(Some([7; 32])));
        assert!(seeded.contains("rng_seed: Some"));
        assert!(format!("{:?}", endpoint_config(None)).contains("rng_seed: None"));
    }
}
