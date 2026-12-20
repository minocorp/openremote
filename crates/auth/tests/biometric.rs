use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use openremote_auth::{AuthError, BiometricError, BiometricKey, SignFuture, verify_biometric};
use rcgen::{KeyPair, PKCS_ECDSA_P256_SHA256, PublicKeyData};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair};

const P256_SPKI: &[u8] = include_bytes!("fixtures/p256.spki.der");
const P256_SIGNATURE: &[u8] = include_bytes!("fixtures/p256.sig");
const RSA_SPKI: &[u8] = include_bytes!("fixtures/rsa2048.spki.der");
const RSA_PSS_SIGNATURE: &[u8] = include_bytes!("fixtures/rsa2048-pss.sig");
const RSA_PKCS1_SIGNATURE: &[u8] = include_bytes!("fixtures/rsa2048-pkcs1.sig");

fn exporter() -> [u8; 32] {
    [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
        28, 29, 30, 31,
    ]
}

fn other_exporter() -> [u8; 32] {
    [0xee; 32]
}

struct SoftwareKey {
    public_key: Vec<u8>,
    pair: EcdsaKeyPair,
}

impl SoftwareKey {
    fn generate() -> Result<Self, Box<dyn std::error::Error>> {
        let generated = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
        let pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_ASN1_SIGNING,
            &generated.serialize_der(),
            &SystemRandom::new(),
        )
        .map_err(|rejected| rejected.to_string())?;
        Ok(Self {
            public_key: generated.subject_public_key_info(),
            pair,
        })
    }
}

impl BiometricKey for SoftwareKey {
    fn public_key(&self) -> &[u8] {
        &self.public_key
    }

    fn sign(&self, exporter: [u8; 32]) -> SignFuture<'_> {
        Box::pin(async move {
            self.pair
                .sign(&SystemRandom::new(), &exporter)
                .map(|signature| signature.as_ref().to_vec())
                .map_err(|_| BiometricError::Failed("ring refused to sign".to_owned()))
        })
    }
}

fn ready<T>(future: impl Future<Output = T>) -> T {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("the software key signs without waiting"),
    }
}

#[test]
fn a_p256_ecdsa_der_signature_over_the_exporter_verifies() {
    assert!(verify_biometric(P256_SPKI, &exporter(), P256_SIGNATURE).is_ok());
}

#[test]
fn an_rsa_2048_pkcs1_sha256_signature_over_the_exporter_verifies() {
    assert!(verify_biometric(RSA_SPKI, &exporter(), RSA_PKCS1_SIGNATURE).is_ok());
}

#[test]
fn an_rsa_pss_signature_is_refused_because_windows_hello_signs_with_pkcs1() {
    assert!(matches!(
        verify_biometric(RSA_SPKI, &exporter(), RSA_PSS_SIGNATURE),
        Err(AuthError::BadSignature)
    ));
}

#[test]
fn a_signature_from_another_connection_does_not_verify() {
    for (key, signature) in [(P256_SPKI, P256_SIGNATURE), (RSA_SPKI, RSA_PKCS1_SIGNATURE)] {
        assert!(matches!(
            verify_biometric(key, &other_exporter(), signature),
            Err(AuthError::BadSignature)
        ));
    }
}

#[test]
fn a_tampered_signature_does_not_verify() {
    let mut signature = P256_SIGNATURE.to_vec();
    let last = signature.len() - 1;
    signature[last] ^= 1;

    assert!(matches!(
        verify_biometric(P256_SPKI, &exporter(), &signature),
        Err(AuthError::BadSignature)
    ));
}

#[test]
fn a_signature_made_with_the_other_key_type_does_not_verify() {
    assert!(matches!(
        verify_biometric(RSA_SPKI, &exporter(), P256_SIGNATURE),
        Err(AuthError::BadSignature)
    ));
    assert!(matches!(
        verify_biometric(P256_SPKI, &exporter(), RSA_PKCS1_SIGNATURE),
        Err(AuthError::BadSignature)
    ));
}

#[test]
fn keys_other_than_p256_and_rsa_are_unsupported() {
    let p384 = KeyPair::generate().unwrap().subject_public_key_info();

    for key in [
        p384.as_slice(),
        b"",
        b"not der",
        &P256_SPKI[..P256_SPKI.len() - 1],
    ] {
        assert!(matches!(
            verify_biometric(key, &exporter(), P256_SIGNATURE),
            Err(AuthError::UnsupportedKey)
        ));
    }
}

#[test]
fn a_biometric_key_signature_verifies_against_its_own_public_key() {
    let key = SoftwareKey::generate().unwrap();

    let signature = ready(key.sign(exporter())).unwrap();

    assert!(verify_biometric(key.public_key(), &exporter(), &signature).is_ok());
    assert!(verify_biometric(key.public_key(), &other_exporter(), &signature).is_err());
}
