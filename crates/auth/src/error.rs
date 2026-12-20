#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("cannot generate a TLS identity")]
    Generate(#[from] rcgen::Error),
    #[error("malformed certificate")]
    MalformedCertificate,
    #[error("unsupported or malformed public key")]
    UnsupportedKey,
    #[error("the biometric signature does not verify")]
    BadSignature,
    #[error("the host key differs from the pinned one")]
    HostKeyChanged,
    #[error("malformed fingerprint")]
    MalformedFingerprint,
}
