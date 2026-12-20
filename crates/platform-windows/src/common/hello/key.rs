use openremote_auth::{BiometricError, BiometricKey, SignFuture};
use windows::Security::Credentials::{
    KeyCredential, KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialRetrievalResult,
    KeyCredentialStatus,
};
use windows::Security::Cryptography::Core::CryptographicPublicKeyBlobType;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Storage::Streams::IBuffer;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows_core::{Array, HSTRING};

use super::status::outcome;
use crate::WindowsError;

#[derive(Debug)]
pub struct HelloKey {
    credential: KeyCredential,
    public_key: Vec<u8>,
}

impl HelloKey {
    pub async fn open_or_create(name: &str) -> Result<Self, BiometricError> {
        unsafe { CoIncrementMTAUsage() }
            .map(drop)
            .map_err(failed("CoIncrementMTAUsage"))?;
        let supported = KeyCredentialManager::IsSupportedAsync()
            .map_err(failed("KeyCredentialManager::IsSupportedAsync"))?
            .await
            .map_err(failed("KeyCredentialManager::IsSupportedAsync"))?;
        if !supported {
            return Err(BiometricError::Unavailable);
        }
        let opened = KeyCredentialManager::OpenAsync(&HSTRING::from(name))
            .map_err(failed("KeyCredentialManager::OpenAsync"))?
            .await
            .map_err(failed("KeyCredentialManager::OpenAsync"))?;
        let retrieved = if status(&opened)? == KeyCredentialStatus::NotFound {
            KeyCredentialManager::RequestCreateAsync(
                &HSTRING::from(name),
                KeyCredentialCreationOption::FailIfExists,
            )
            .map_err(failed("KeyCredentialManager::RequestCreateAsync"))?
            .await
            .map_err(failed("KeyCredentialManager::RequestCreateAsync"))?
        } else {
            opened
        };
        outcome(status(&retrieved)?.0)?;
        let credential = retrieved
            .Credential()
            .map_err(failed("KeyCredentialRetrievalResult::Credential"))?;
        let public_key = credential
            .RetrievePublicKeyWithBlobType(CryptographicPublicKeyBlobType::X509SubjectPublicKeyInfo)
            .and_then(|buffer| bytes(&buffer))
            .map_err(failed("KeyCredential::RetrievePublicKeyWithBlobType"))?;
        Ok(Self {
            credential,
            public_key,
        })
    }
}

impl BiometricKey for HelloKey {
    fn public_key(&self) -> &[u8] {
        &self.public_key
    }

    fn sign(&self, exporter: [u8; 32]) -> SignFuture<'_> {
        Box::pin(async move {
            let operation = CryptographicBuffer::CreateFromByteArray(&exporter)
                .and_then(|data| self.credential.RequestSignAsync(&data))
                .map_err(failed("KeyCredential::RequestSignAsync"))?;
            let signed = operation
                .await
                .map_err(failed("KeyCredential::RequestSignAsync"))?;
            outcome(
                signed
                    .Status()
                    .map_err(failed("KeyCredentialOperationResult::Status"))?
                    .0,
            )?;
            signed
                .Result()
                .and_then(|buffer| bytes(&buffer))
                .map_err(failed("KeyCredentialOperationResult::Result"))
        })
    }
}

fn status(result: &KeyCredentialRetrievalResult) -> Result<KeyCredentialStatus, BiometricError> {
    result
        .Status()
        .map_err(failed("KeyCredentialRetrievalResult::Status"))
}

fn bytes(buffer: &IBuffer) -> windows_core::Result<Vec<u8>> {
    let mut array = Array::<u8>::new();
    CryptographicBuffer::CopyToByteArray(buffer, &mut array)?;
    Ok(array.to_vec())
}

fn failed(call: &'static str) -> impl Fn(windows_core::Error) -> BiometricError {
    move |error| {
        BiometricError::Failed(
            WindowsError::Os {
                call,
                code: error.code().0,
            }
            .to_string(),
        )
    }
}
