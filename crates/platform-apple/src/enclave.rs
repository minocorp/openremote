use std::{
    ptr::{self, NonNull},
    sync::{Mutex, PoisonError},
};

use block2::RcBlock;
use futures::channel::oneshot;
use objc2::runtime::Bool;
use objc2_core_foundation::{CFData, CFError, CFRetained, CFString, CFType};
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAAccessControlOperation, LAContext};
use objc2_security::{
    SecAccessControl, SecAccessControlCreateFlags, SecItemCopyMatching, SecItemDelete, SecKey,
    kSecAttrAccessControl, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, kSecAttrApplicationTag,
    kSecAttrIsPermanent, kSecAttrKeyClass, kSecAttrKeyClassPrivate, kSecAttrKeySizeInBits, kSecAttrKeyType,
    kSecAttrKeyTypeECSECPrimeRandom, kSecAttrTokenID, kSecAttrTokenIDSecureEnclave, kSecClass, kSecClassKey,
    kSecKeyAlgorithmECDSASignatureMessageX962SHA256, kSecMatchLimit, kSecMatchLimitOne, kSecPrivateKeyAttrs,
    kSecReturnRef, kSecUseAuthenticationContext, kSecUseDataProtectionKeychain,
};
use openremote_auth::{BiometricError, BiometricKey, SignFuture};

use crate::{cf, error::AppleError};

const TAG: &[u8] = b"io.minocorp.openremote.biometric";
const KEY_BITS: i64 = 256;
const UNCOMPRESSED_POINT: usize = 65;
const SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86,
    0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
const ITEM_NOT_FOUND: i32 = -25_300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecureEnclaveKey {
    public_key: Vec<u8>,
    reason: String,
}

impl SecureEnclaveKey {
    pub fn load(reason: impl Into<String>) -> Result<Option<Self>, AppleError> {
        let Some(private) = find_private_key(None)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            public_key: public_spki(&private).ok_or(AppleError::Unavailable("enclave public key"))?,
            reason: reason.into(),
        }))
    }

    pub fn create(reason: impl Into<String>) -> Result<Self, AppleError> {
        delete_private_key()?;
        let access = access_control()?;
        let tag = CFData::from_bytes(TAG);
        let private_attributes = cf::dictionary(&[
            (unsafe { kSecAttrIsPermanent }, cf::boolean(true)),
            (unsafe { kSecAttrApplicationTag }, &tag),
            (unsafe { kSecAttrAccessControl }, &access),
        ]);
        let bits = cf::int(KEY_BITS);
        let attributes = unsafe {
            cf::dictionary(&[
                (kSecAttrKeyType, kSecAttrKeyTypeECSECPrimeRandom),
                (kSecAttrKeySizeInBits, &bits),
                (kSecAttrTokenID, kSecAttrTokenIDSecureEnclave),
                (kSecUseDataProtectionKeychain, cf::boolean(true)),
                (kSecPrivateKeyAttrs, &private_attributes),
            ])
        };
        let mut error: *mut CFError = ptr::null_mut();
        let private = unsafe { SecKey::new_random_key(attributes.as_opaque(), &raw mut error) };
        let _error = cf::take_created(error);
        let private = private.ok_or(AppleError::Unavailable("Secure Enclave key"))?;
        Ok(Self {
            public_key: public_spki(&private).ok_or(AppleError::Unavailable("enclave public key"))?,
            reason: reason.into(),
        })
    }
}

impl BiometricKey for SecureEnclaveKey {
    fn public_key(&self) -> &[u8] {
        &self.public_key
    }

    fn sign(&self, exporter: [u8; 32]) -> SignFuture<'_> {
        let (sender, receiver) = oneshot::channel();
        begin_signing(&self.reason, exporter, sender);
        Box::pin(async move {
            receiver.await.unwrap_or_else(|_| {
                Err(BiometricError::Failed(
                    "the prompt went away without an answer".to_owned(),
                ))
            })
        })
    }
}

type Answer = oneshot::Sender<Result<Vec<u8>, BiometricError>>;

fn begin_signing(reason: &str, exporter: [u8; 32], answer: Answer) {
    let access = match access_control() {
        Ok(access) => access,
        Err(error) => {
            let _ = answer.send(Err(BiometricError::Failed(error.to_string())));
            return;
        }
    };
    let context = unsafe { LAContext::new() };
    let answer = Mutex::new(Some(answer));
    let reply_context = context.clone();
    let reply = RcBlock::new(move |success: Bool, error: *mut NSError| {
        let result = if success.as_bool() {
            sign_after_prompt(&reply_context, &exporter)
        } else {
            Err(unsafe { error.as_ref() }
                .map_or(BiometricError::Unavailable, |error| biometric_error(error.code())))
        };
        if let Some(answer) = answer.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = answer.send(result);
        }
    });
    unsafe {
        context.evaluateAccessControl_operation_localizedReason_reply(
            &access,
            LAAccessControlOperation::UseKeySign,
            &NSString::from_str(reason),
            &reply,
        );
    }
}

fn sign_after_prompt(context: &LAContext, exporter: &[u8; 32]) -> Result<Vec<u8>, BiometricError> {
    let private = find_private_key(Some(context))
        .map_err(|error| BiometricError::Failed(error.to_string()))?
        .ok_or(BiometricError::Unavailable)?;
    sign_message(&private, exporter).map_err(BiometricError::Failed)
}

fn sign_message(private: &SecKey, message: &[u8]) -> Result<Vec<u8>, String> {
    let data = CFData::from_bytes(message);
    let mut error: *mut CFError = ptr::null_mut();
    let signature = unsafe {
        private.signature(
            kSecKeyAlgorithmECDSASignatureMessageX962SHA256,
            &data,
            &raw mut error,
        )
    };
    let error = cf::take_created(error);
    signature.map(|signature| signature.to_vec()).ok_or_else(|| {
        error.map_or_else(
            || "the enclave did not sign".to_owned(),
            |error| error_text(&error),
        )
    })
}

fn public_spki(private: &SecKey) -> Option<Vec<u8>> {
    let public = unsafe { private.public_key() }?;
    let mut error: *mut CFError = ptr::null_mut();
    let point = unsafe { public.external_representation(&raw mut error) };
    let _error = cf::take_created(error);
    p256_spki(&point?.to_vec())
}

pub(crate) fn p256_spki(point: &[u8]) -> Option<Vec<u8>> {
    (point.len() == UNCOMPRESSED_POINT && point.first() == Some(&0x04))
        .then(|| [&SPKI_PREFIX[..], point].concat())
}

fn find_private_key(context: Option<&LAContext>) -> Result<Option<CFRetained<SecKey>>, AppleError> {
    let tag = CFData::from_bytes(TAG);
    let mut pairs: Vec<(&CFString, &CFType)> = unsafe {
        vec![
            (kSecClass, kSecClassKey),
            (kSecAttrKeyClass, kSecAttrKeyClassPrivate),
            (kSecAttrApplicationTag, &tag),
            (kSecUseDataProtectionKeychain, cf::boolean(true)),
            (kSecReturnRef, cf::boolean(true)),
            (kSecMatchLimit, kSecMatchLimitOne),
        ]
    };
    let context_object = context.map(|context| {
        let pointer = NonNull::from(context).cast::<CFType>();
        unsafe { pointer.as_ref() }
    });
    if let Some(context) = context_object {
        pairs.push((unsafe { kSecUseAuthenticationContext }, context));
    }
    let query = cf::dictionary(&pairs);
    let mut found: *const CFType = ptr::null();
    let status = unsafe { SecItemCopyMatching(query.as_opaque(), &raw mut found) };
    let found = cf::take_created(found.cast_mut());
    match status {
        0 => Ok(found.and_then(|key| key.downcast::<SecKey>().ok())),
        ITEM_NOT_FOUND => Ok(None),
        status => Err(AppleError::Os {
            call: "SecItemCopyMatching",
            status,
        }),
    }
}

fn delete_private_key() -> Result<(), AppleError> {
    let tag = CFData::from_bytes(TAG);
    let query = unsafe {
        cf::dictionary(&[
            (kSecClass, kSecClassKey),
            (kSecAttrApplicationTag, &tag),
            (kSecUseDataProtectionKeychain, cf::boolean(true)),
        ])
    };
    match unsafe { SecItemDelete(query.as_opaque()) } {
        0 | ITEM_NOT_FOUND => Ok(()),
        status => Err(AppleError::Os {
            call: "SecItemDelete",
            status,
        }),
    }
}

fn access_control() -> Result<CFRetained<SecAccessControl>, AppleError> {
    let mut error: *mut CFError = ptr::null_mut();
    let access = unsafe {
        SecAccessControl::with_flags(
            None,
            kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            SecAccessControlCreateFlags::PrivateKeyUsage | SecAccessControlCreateFlags::BiometryCurrentSet,
            &raw mut error,
        )
    };
    let _error = cf::take_created(error);
    access.ok_or(AppleError::Unavailable("access control"))
}

pub(crate) fn biometric_error(code: isize) -> BiometricError {
    match code {
        -2 | -3 | -4 | -9 => BiometricError::Canceled,
        -8..=-5 | -13..=-11 => BiometricError::Unavailable,
        other => BiometricError::Failed(format!("LocalAuthentication error {other}")),
    }
}

fn error_text(error: &CFError) -> String {
    error
        .description()
        .map_or_else(|| "the enclave did not sign".to_owned(), |text| text.to_string())
}

#[cfg(test)]
mod tests {
    use objc2_security::kSecAttrKeyTypeECSECPrimeRandom;

    use super::*;

    fn software_key() -> CFRetained<SecKey> {
        let bits = cf::int(KEY_BITS);
        let attributes = unsafe {
            cf::dictionary(&[
                (kSecAttrKeyType, kSecAttrKeyTypeECSECPrimeRandom),
                (kSecAttrKeySizeInBits, &bits),
            ])
        };
        unsafe { SecKey::new_random_key(attributes.as_opaque(), ptr::null_mut()) }.unwrap()
    }

    #[test]
    fn an_uncompressed_p256_point_is_wrapped_as_spki() {
        let point = [[0x04].as_slice(), &[7; 64]].concat();
        let spki = p256_spki(&point).unwrap();
        assert_eq!(spki.len(), 91);
        assert_eq!(&spki[..26], &SPKI_PREFIX);
        assert_eq!(&spki[26..], &point[..]);
    }

    #[test]
    fn anything_but_an_uncompressed_point_is_rejected() {
        assert_eq!(p256_spki(&[0x02; 33]), None);
        assert_eq!(p256_spki(&[0x05; 65]), None);
        assert_eq!(p256_spki(&[]), None);
    }

    #[test]
    fn signatures_made_the_enclave_way_verify_against_the_published_key() {
        let private = software_key();
        let spki = public_spki(&private).unwrap();
        let exporter = [42; 32];
        let signature = sign_message(&private, &exporter).unwrap();
        openremote_auth::verify_biometric(&spki, &exporter, &signature).unwrap();
        assert!(openremote_auth::verify_biometric(&spki, &[43; 32], &signature).is_err());
    }

    #[test]
    fn local_authentication_errors_map_to_canceled_unavailable_or_failed() {
        for code in [-2, -3, -4, -9] {
            assert!(
                matches!(biometric_error(code), BiometricError::Canceled),
                "{code}"
            );
        }
        for code in [-5, -6, -7, -8, -11, -12, -13] {
            assert!(
                matches!(biometric_error(code), BiometricError::Unavailable),
                "{code}"
            );
        }
        assert!(matches!(biometric_error(-1), BiometricError::Failed(_)));
    }

    #[test]
    #[ignore = "needs a Secure Enclave, enrolled biometrics, a signed app with a keychain entitlement and a person at the prompt"]
    fn the_enclave_key_signs_after_the_prompt() {
        let key = SecureEnclaveKey::create("Sign in to Mac mini").unwrap();
        let signature = futures::executor::block_on(key.sign([1; 32])).unwrap();
        openremote_auth::verify_biometric(key.public_key(), &[1; 32], &signature).unwrap();
    }
}
