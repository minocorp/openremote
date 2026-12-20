use std::slice;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    CryptUnprotectData,
};
use windows_core::PCWSTR;

use crate::error::{OsContext, WindowsError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    User,
    Machine,
}

impl Scope {
    fn flags(self) -> u32 {
        match self {
            Self::User => CRYPTPROTECT_UI_FORBIDDEN,
            Self::Machine => CRYPTPROTECT_UI_FORBIDDEN | CRYPTPROTECT_LOCAL_MACHINE,
        }
    }
}

pub(crate) fn seal(scope: Scope, secret: &[u8], entropy: &[u8]) -> Result<Vec<u8>, WindowsError> {
    let input = blob(secret)?;
    let entropy = blob(entropy)?;
    let mut output = empty();
    unsafe {
        CryptProtectData(
            &raw const input,
            PCWSTR::null(),
            Some(&raw const entropy),
            None,
            None,
            scope.flags(),
            &raw mut output,
        )
    }
    .os("CryptProtectData")?;
    Ok(take(output))
}

pub(crate) fn unseal(sealed: &[u8], entropy: &[u8]) -> Result<Vec<u8>, WindowsError> {
    let input = blob(sealed)?;
    let entropy = blob(entropy)?;
    let mut output = empty();
    unsafe {
        CryptUnprotectData(
            &raw const input,
            None,
            Some(&raw const entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &raw mut output,
        )
    }
    .os("CryptUnprotectData")?;
    Ok(take(output))
}

fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, WindowsError> {
    let len =
        u32::try_from(bytes.len()).map_err(|_| WindowsError::Unsupported("secrets of 4 GiB or more"))?;
    Ok(CRYPT_INTEGER_BLOB {
        cbData: len,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

fn empty() -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    }
}

fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if blob.pbData.is_null() {
        return Vec::new();
    }
    let len = blob.cbData as usize;
    let bytes = unsafe { slice::from_raw_parts(blob.pbData, len) }.to_vec();
    unsafe {
        std::ptr::write_bytes(blob.pbData, 0, len);
        LocalFree(Some(HLOCAL(blob.pbData.cast())));
    }
    bytes
}
