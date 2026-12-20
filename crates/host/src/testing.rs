use openremote_media::{CodecCaps, StreamBackend};
use openremote_testkit::FakeStream;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};

const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86,
    0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

pub(crate) struct SoftwareKey {
    pub(crate) public_key: Vec<u8>,
    pair: EcdsaKeyPair,
}

impl SoftwareKey {
    pub(crate) fn generate() -> Self {
        let random = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &random).unwrap();
        let public_key = [&P256_SPKI_PREFIX[..], pair.public_key().as_ref()].concat();
        Self { public_key, pair }
    }

    pub(crate) fn sign(&self, exporter: &[u8; 32]) -> Vec<u8> {
        self.pair
            .sign(&SystemRandom::new(), exporter)
            .unwrap()
            .as_ref()
            .to_vec()
    }
}

pub(crate) fn caps() -> CodecCaps {
    FakeStream::default().caps()
}
