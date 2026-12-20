use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE};

#[derive(Debug)]
pub(crate) struct OwnedHandle(usize);

impl OwnedHandle {
    pub(crate) fn new(handle: HANDLE) -> Self {
        Self(handle.0.expose_provenance())
    }

    pub(crate) fn get(&self) -> HANDLE {
        HANDLE(std::ptr::with_exposed_provenance_mut::<c_void>(self.0))
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        let handle = self.get();
        if !handle.is_invalid() && !handle.0.is_null() {
            unsafe { CloseHandle(handle) }.ok();
        }
    }
}
