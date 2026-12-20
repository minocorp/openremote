use std::fmt;
use std::sync::Arc;

use quinn::Connection;
use quinn::crypto::rustls::{NoInitialCipherSuite, QuicClientConfig, QuicServerConfig};
use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{CertificateError, DigitallySignedStruct, DistinguishedName, SignatureScheme};

const EXPORTER_LABEL: &[u8] = b"EXPORTER-openremote-biometric";
pub const EXPORTER_LEN: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    #[error("TLS setup failed: {0}")]
    Rustls(#[from] rustls::Error),
    #[error("QUIC needs a TLS 1.3 AES-128-GCM suite: {0}")]
    NoInitialCipherSuite(#[from] NoInitialCipherSuite),
    #[error("the connection has no TLS exporter")]
    Exporter,
}

pub struct Identity {
    certificate: CertificateDer<'static>,
    private_key: PrivatePkcs8KeyDer<'static>,
}

impl Identity {
    pub fn new(certificate_der: Vec<u8>, private_key_pkcs8_der: Vec<u8>) -> Self {
        Self {
            certificate: CertificateDer::from(certificate_der),
            private_key: PrivatePkcs8KeyDer::from(private_key_pkcs8_der),
        }
    }

    fn chain(&self) -> Vec<CertificateDer<'static>> {
        vec![self.certificate.clone()]
    }

    fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(self.private_key.clone_key())
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("certificate_len", &self.certificate.len())
            .finish_non_exhaustive()
    }
}

pub trait PinCheck: Send + Sync {
    fn accepts(&self, certificate_der: &[u8]) -> bool;
}

impl<F: Fn(&[u8]) -> bool + Send + Sync> PinCheck for F {
    fn accepts(&self, certificate_der: &[u8]) -> bool {
        self(certificate_der)
    }
}

#[derive(Clone)]
pub struct ServerTls(Arc<QuicServerConfig>);

impl ServerTls {
    pub(crate) fn new(identity: &Identity, alpn_protocols: Vec<Vec<u8>>) -> Result<Self, TlsError> {
        let provider = provider();
        let verifier = AnyClientCert {
            algorithms: provider.signature_verification_algorithms,
        };
        let mut config = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_client_cert_verifier(Arc::new(verifier))
            .with_single_cert(identity.chain(), identity.key())?;
        config.alpn_protocols = alpn_protocols;
        config.send_tls13_tickets = 0;
        Ok(Self(Arc::new(QuicServerConfig::try_from(config)?)))
    }

    pub(crate) fn crypto(&self) -> Arc<QuicServerConfig> {
        Arc::clone(&self.0)
    }
}

impl fmt::Debug for ServerTls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerTls").finish_non_exhaustive()
    }
}

pub(crate) fn client_crypto(
    identity: &Identity,
    pin: Arc<dyn PinCheck>,
    alpn: Vec<u8>,
) -> Result<QuicClientConfig, TlsError> {
    let provider = provider();
    let verifier = PinnedServer {
        pin,
        algorithms: provider.signature_verification_algorithms,
    };
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_client_auth_cert(identity.chain(), identity.key())?;
    config.alpn_protocols = vec![alpn];
    config.resumption = Resumption::disabled();
    Ok(QuicClientConfig::try_from(config)?)
}

pub fn biometric_exporter(connection: &Connection) -> Result<[u8; EXPORTER_LEN], TlsError> {
    let mut output = [0; EXPORTER_LEN];
    connection
        .export_keying_material(&mut output, EXPORTER_LABEL, &[])
        .map_err(|_| TlsError::Exporter)?;
    Ok(output)
}

pub fn peer_certificate(connection: &Connection) -> Option<Vec<u8>> {
    let chain = connection
        .peer_identity()?
        .downcast::<Vec<CertificateDer<'static>>>()
        .ok()?;
    chain.first().map(|certificate| certificate.to_vec())
}

#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn well_formed(certificate: &CertificateDer<'_>) -> Result<(), rustls::Error> {
    ParsedCertificate::try_from(certificate).map(drop)
}

struct PinnedServer {
    pin: Arc<dyn PinCheck>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl fmt::Debug for PinnedServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedServer").finish_non_exhaustive()
    }
}

impl ServerCertVerifier for PinnedServer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        well_formed(end_entity)?;
        if self.pin.accepts(end_entity) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

#[derive(Debug)]
struct AnyClientCert {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for AnyClientCert {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        well_formed(end_entity).map(|()| ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server_name() -> ServerName<'static> {
        ServerName::try_from("host.example.com").unwrap()
    }

    fn self_signed() -> CertificateDer<'static> {
        let certified = rcgen::generate_simple_self_signed(vec!["mac-mini.example.com".into()]).unwrap();
        certified.cert.der().clone()
    }

    fn pinned(expected: Vec<u8>) -> PinnedServer {
        let pin: Arc<dyn PinCheck> = Arc::new(move |der: &[u8]| der == expected.as_slice());
        PinnedServer {
            pin,
            algorithms: provider().signature_verification_algorithms,
        }
    }

    #[test]
    fn the_viewer_accepts_only_the_pinned_certificate() {
        let host = self_signed();
        let other = self_signed();
        let verifier = pinned(host.to_vec());
        let check = |cert: &CertificateDer<'_>| {
            verifier.verify_server_cert(cert, &[], &server_name(), &[], UnixTime::now())
        };
        assert!(check(&host).is_ok());
        assert_eq!(
            check(&other).unwrap_err(),
            rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)
        );
    }

    #[test]
    fn malformed_certificates_are_rejected_before_the_pin_is_consulted() {
        let garbage = CertificateDer::from(vec![0x30, 0x03, 0x02, 0x01, 0x00]);
        let verifier = pinned(garbage.to_vec());
        assert!(
            verifier
                .verify_server_cert(&garbage, &[], &server_name(), &[], UnixTime::now())
                .is_err()
        );
        let any = AnyClientCert {
            algorithms: provider().signature_verification_algorithms,
        };
        assert!(any.verify_client_cert(&garbage, &[], UnixTime::now()).is_err());
        assert!(
            any.verify_client_cert(&self_signed(), &[], UnixTime::now())
                .is_ok()
        );
        assert!(any.client_auth_mandatory());
    }

    #[test]
    fn the_identity_never_prints_its_key() {
        let identity = Identity::new(vec![1, 2, 3], vec![0xaa; 48]);
        let printed = format!("{identity:?}");
        assert!(printed.contains("certificate_len: 3"));
        assert!(!printed.contains("170"));
    }

    #[test]
    fn a_bad_private_key_is_reported_while_building_the_configuration() {
        let identity = Identity::new(self_signed().to_vec(), vec![1, 2, 3]);
        assert!(matches!(
            ServerTls::new(&identity, vec![]),
            Err(TlsError::Rustls(_))
        ));
    }
}
