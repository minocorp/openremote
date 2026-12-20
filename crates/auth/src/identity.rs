use std::fmt;
use std::time::SystemTime;

use rcgen::{CertificateParams, DnType, KeyPair, PKCS_ECDSA_P256_SHA256};
use time::{Duration, OffsetDateTime};

use crate::{AuthError, Fingerprint, der};

const SUBJECT: &str = "openremote";
const HUNDRED_YEARS: Duration = Duration::days(36_525);

#[derive(Clone, PartialEq, Eq)]
pub struct TlsIdentity {
    pub certificate_der: Vec<u8>,
    pub private_key_der: Vec<u8>,
}

impl fmt::Debug for TlsIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsIdentity")
            .field(
                "certificate",
                &certificate_fingerprint(&self.certificate_der).ok(),
            )
            .finish_non_exhaustive()
    }
}

pub fn generate_tls_identity(issued_at: SystemTime) -> Result<TlsIdentity, AuthError> {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
    let mut params = CertificateParams::new(vec![SUBJECT.to_owned()])?;
    params.distinguished_name.push(DnType::CommonName, SUBJECT);
    params.not_before = OffsetDateTime::from(issued_at);
    params.not_after = params.not_before.saturating_add(HUNDRED_YEARS);
    let certificate = params.self_signed(&key)?;
    Ok(TlsIdentity {
        certificate_der: certificate.der().to_vec(),
        private_key_der: key.serialize_der(),
    })
}

pub fn certificate_fingerprint(certificate_der: &[u8]) -> Result<Fingerprint, AuthError> {
    der::certificate_spki(certificate_der)
        .map(Fingerprint::of)
        .ok_or(AuthError::MalformedCertificate)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinCheck {
    Matched,
    Pinned,
}

pub fn check_pin(pinned: &mut Option<Fingerprint>, presented: Fingerprint) -> Result<PinCheck, AuthError> {
    match pinned {
        None => {
            *pinned = Some(presented);
            Ok(PinCheck::Pinned)
        }
        Some(known) if *known == presented => Ok(PinCheck::Matched),
        Some(_) => Err(AuthError::HostKeyChanged),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration as StdDuration;

    use rcgen::PublicKeyData;

    use super::*;

    const DEC_19_2026: StdDuration = StdDuration::from_hours(499_344);

    fn identity() -> TlsIdentity {
        generate_tls_identity(SystemTime::UNIX_EPOCH + DEC_19_2026).unwrap()
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|window| window == needle)
    }

    #[test]
    fn the_certificate_carries_the_generated_p256_key() {
        let identity = identity();
        let key = KeyPair::try_from(identity.private_key_der.as_slice()).unwrap();

        let spki = der::certificate_spki(&identity.certificate_der).unwrap();

        assert_eq!(spki, key.subject_public_key_info().as_slice());
        let info = der::public_key_info(spki).unwrap();
        assert_eq!(
            (info.algorithm, info.parameter),
            (der::EC_PUBLIC_KEY, Some(der::P256))
        );
    }

    #[test]
    fn the_certificate_is_valid_for_a_hundred_years_from_issue() {
        let certificate = identity().certificate_der;

        assert!(contains(&certificate, b"261219000000Z"));
        assert!(contains(&certificate, b"21261220000000Z"));
    }

    #[test]
    fn every_identity_has_a_fresh_key() {
        let first = identity();
        let second = identity();

        assert_ne!(first.private_key_der, second.private_key_der);
        assert_ne!(
            certificate_fingerprint(&first.certificate_der).unwrap(),
            certificate_fingerprint(&second.certificate_der).unwrap()
        );
    }

    #[test]
    fn the_certificate_fingerprint_is_the_sha256_of_the_public_key_info() {
        let identity = identity();
        let key = KeyPair::try_from(identity.private_key_der.as_slice()).unwrap();

        assert_eq!(
            certificate_fingerprint(&identity.certificate_der).unwrap(),
            Fingerprint::of(&key.subject_public_key_info())
        );
    }

    #[test]
    fn a_truncated_certificate_has_no_fingerprint() {
        let certificate = identity().certificate_der;

        let truncated = &certificate[..certificate.len() / 2];

        assert!(matches!(
            certificate_fingerprint(truncated),
            Err(AuthError::MalformedCertificate)
        ));
    }

    #[test]
    fn the_debug_form_hides_the_private_key() {
        let identity = identity();

        let debug = format!("{identity:?}");

        assert!(debug.contains("Fingerprint("), "{debug}");
        assert!(!debug.contains("private"), "{debug}");
    }

    #[test]
    fn the_first_connection_pins_the_presented_key() {
        let mut pinned = None;

        assert_eq!(
            check_pin(&mut pinned, Fingerprint([1; 32])).unwrap(),
            PinCheck::Pinned
        );
        assert_eq!(pinned, Some(Fingerprint([1; 32])));
    }

    #[test]
    fn the_same_key_matches_the_pin() {
        let mut pinned = Some(Fingerprint([1; 32]));

        assert_eq!(
            check_pin(&mut pinned, Fingerprint([1; 32])).unwrap(),
            PinCheck::Matched
        );
    }

    #[test]
    fn a_different_key_is_a_changed_host_key_and_keeps_the_old_pin() {
        let mut pinned = Some(Fingerprint([1; 32]));

        assert!(matches!(
            check_pin(&mut pinned, Fingerprint([2; 32])),
            Err(AuthError::HostKeyChanged)
        ));
        assert_eq!(pinned, Some(Fingerprint([1; 32])));
    }
}
