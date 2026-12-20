use std::{thread, time::Duration};

use windows::Win32::{
    Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner, IsClipboardFormatAvailable,
            OpenClipboard, SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
    },
};

use crate::error::{OsContext, WindowsError};

const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY: Duration = Duration::from_millis(10);

#[derive(Debug)]
pub(crate) struct Session(());

#[expect(
    clippy::unused_self,
    reason = "taking the session proves the clipboard is open"
)]
impl Session {
    pub(crate) fn open(owner: HWND) -> Result<Self, WindowsError> {
        let mut attempt = 1;
        loop {
            match unsafe { OpenClipboard(Some(owner)) }.os("OpenClipboard") {
                Ok(()) => return Ok(Self(())),
                Err(error) if attempt >= OPEN_ATTEMPTS => return Err(error),
                Err(_) => {
                    attempt += 1;
                    thread::sleep(OPEN_RETRY);
                }
            }
        }
    }

    pub(crate) fn empty(&self) -> Result<(), WindowsError> {
        unsafe { EmptyClipboard() }.os("EmptyClipboard")
    }

    pub(crate) fn get(&self, id: u32) -> Option<Vec<u8>> {
        let handle = unsafe { GetClipboardData(id) }.ok()?;
        read_global(HGLOBAL(handle.0))
    }

    pub(crate) fn set(&self, id: u32, bytes: &[u8]) -> Result<(), WindowsError> {
        set_data(id, bytes)
    }

    pub(crate) fn promise(&self, id: u32) {
        unsafe { SetClipboardData(id, None) }.ok();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { CloseClipboard() }.ok();
    }
}

pub(crate) fn set_data(id: u32, bytes: &[u8]) -> Result<(), WindowsError> {
    let global = write_global(bytes)?;
    match unsafe { SetClipboardData(id, Some(HANDLE(global.0))) }.os("SetClipboardData") {
        Ok(_) => Ok(()),
        Err(error) => {
            free_global(global);
            Err(error)
        }
    }
}

pub(crate) fn is_available(id: u32) -> bool {
    unsafe { IsClipboardFormatAvailable(id) }.is_ok()
}

pub(crate) fn is_owned_by(window: HWND) -> bool {
    unsafe { GetClipboardOwner() }.is_ok_and(|owner| owner == window)
}

fn read_global(global: HGLOBAL) -> Option<Vec<u8>> {
    let size = unsafe { GlobalSize(global) };
    let data = unsafe { GlobalLock(global) };
    if data.is_null() {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) }.to_vec();
    unsafe { GlobalUnlock(global) }.ok();
    Some(bytes)
}

fn write_global(bytes: &[u8]) -> Result<HGLOBAL, WindowsError> {
    let global = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }.os("GlobalAlloc")?;
    let data = unsafe { GlobalLock(global) };
    if data.is_null() {
        free_global(global);
        return Err(WindowsError::Unavailable("clipboard memory"));
    }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), data.cast::<u8>(), bytes.len()) };
    unsafe { GlobalUnlock(global) }.ok();
    Ok(global)
}

fn free_global(global: HGLOBAL) {
    unsafe { GlobalFree(Some(global)) }.ok();
}
