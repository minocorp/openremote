use std::ffi::CStr;

use openremote_media::CallError;

use crate::symbols;

const LOGIN_FRAMEWORK: &CStr = c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";
const LOCK_NOW: &CStr = c"SACLockScreenImmediate";

type LockNow = unsafe extern "C" fn() -> i32;

pub(crate) fn lock_now() -> Result<(), CallError> {
    let lock = lookup().ok_or(CallError::Unsupported)?;
    match unsafe { lock() } {
        0 => Ok(()),
        status => Err(CallError::Failed(format!(
            "SACLockScreenImmediate returned {status}"
        ))),
    }
}

fn lookup() -> Option<LockNow> {
    let symbol = symbols::in_library(LOGIN_FRAMEWORK, LOCK_NOW)?;
    Some(unsafe { std::mem::transmute::<*mut std::ffi::c_void, LockNow>(symbol.as_ptr()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_private_lock_call_is_found_without_calling_it() {
        assert!(lookup().is_some());
    }
}
