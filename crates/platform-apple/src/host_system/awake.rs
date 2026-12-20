use objc2_core_foundation::CFString;

use crate::error::AppleError;

const LEVEL_ON: u32 = 255;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(kind: &CFString, level: u32, name: &CFString, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

#[derive(Debug)]
pub(crate) struct AwakeAssertion(u32);

impl AwakeAssertion {
    pub(crate) fn hold() -> Result<Self, AppleError> {
        let kind = CFString::from_static_str("PreventUserIdleDisplaySleep");
        let name = CFString::from_static_str("OpenRemote session");
        let mut id = 0;
        let status = unsafe { IOPMAssertionCreateWithName(&kind, LEVEL_ON, &name, &raw mut id) };
        AppleError::check("IOPMAssertionCreateWithName", status)?;
        Ok(Self(id))
    }
}

impl Drop for AwakeAssertion {
    fn drop(&mut self) {
        let status = unsafe { IOPMAssertionRelease(self.0) };
        if status != 0 {
            tracing::warn!(status, "could not release the display sleep assertion");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_stays_awake_while_the_assertion_is_held() {
        let held = AwakeAssertion::hold().unwrap();
        assert_ne!(held.0, 0);
    }
}
