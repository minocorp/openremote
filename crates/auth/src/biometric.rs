use std::future::Future;
use std::pin::Pin;

use ring::signature::{
    ECDSA_P256_SHA256_ASN1, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey, VerificationAlgorithm,
};

use crate::{AuthError, der};

pub type SignFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<u8>, BiometricError>> + Send + 'a>>;

pub trait BiometricKey: Send + Sync {
    fn public_key(&self) -> &[u8];
    fn sign(&self, exporter: [u8; 32]) -> SignFuture<'_>;
}

#[derive(Debug, thiserror::Error)]
pub enum BiometricError {
    #[error("the biometric prompt was canceled")]
    Canceled,
    #[error("biometric authentication is unavailable")]
    Unavailable,
    #[error("biometric signing failed: {0}")]
    Failed(String),
}

pub fn verify_biometric(public_key: &[u8], exporter: &[u8; 32], signature: &[u8]) -> Result<(), AuthError> {
    let (algorithm, key) = verification(public_key).ok_or(AuthError::UnsupportedKey)?;
    UnparsedPublicKey::new(algorithm, key)
        .verify(exporter, signature)
        .map_err(|_| AuthError::BadSignature)
}

fn verification(public_key: &[u8]) -> Option<(&'static dyn VerificationAlgorithm, &[u8])> {
    let info = der::public_key_info(public_key)?;
    match (info.algorithm, info.parameter) {
        (der::EC_PUBLIC_KEY, Some(der::P256)) => Some((&ECDSA_P256_SHA256_ASN1, info.key)),
        (der::RSA_ENCRYPTION, None) => Some((&RSA_PKCS1_2048_8192_SHA256, info.key)),
        _ => None,
    }
}
