use std::{sync::mpsc, thread, time::Duration};

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE},
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING, ReadFile, WriteFile,
        },
        System::Pipes::WaitNamedPipeW,
    },
    core::PCWSTR,
};

use crate::{
    error::{OsContext, WindowsError},
    win::{handle::OwnedHandle, wide::wide},
};

const PIPE_NAME: &str = r"\\.\pipe\MTTVirtualDisplayPipe";
const CONNECT_ATTEMPTS: usize = 5;
const BUSY_WAIT_MS: u32 = 1000;
const READ_CHUNK: usize = 512;

pub(crate) fn send(command: &[u8], timeout: Duration) -> Result<(), WindowsError> {
    let name = wide(PIPE_NAME);
    let pipe = connect(&name)?;
    let mut written = 0;
    unsafe { WriteFile(pipe.get(), Some(command), Some(&raw mut written), None) }.os("WriteFile")?;
    let (done, handled) = mpsc::channel();
    thread::Builder::new()
        .name("openremote-vdd-pipe".to_owned())
        .spawn(move || {
            drain(&pipe);
            done.send(()).ok();
        })
        .map_err(|_| WindowsError::Unavailable("a pipe thread"))?;
    handled
        .recv_timeout(timeout)
        .map_err(|_| WindowsError::TimedOut("the Virtual-Display-Driver"))
}

fn connect(name: &[u16]) -> Result<OwnedHandle, WindowsError> {
    for _ in 0..CONNECT_ATTEMPTS {
        match open(name) {
            Ok(pipe) => return Ok(pipe),
            Err(error) if error.code() == ERROR_PIPE_BUSY.to_hresult() => wait_for_instance(name),
            Err(error) if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {
                return Err(WindowsError::Unsupported("the Virtual-Display-Driver"));
            }
            Err(error) => {
                return Err(WindowsError::Os {
                    call: "CreateFileW",
                    code: error.code().0,
                });
            }
        }
    }
    Err(WindowsError::TimedOut("the Virtual-Display-Driver pipe"))
}

fn open(name: &[u16]) -> windows_core::Result<OwnedHandle> {
    unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map(OwnedHandle::new)
}

fn wait_for_instance(name: &[u16]) {
    if !unsafe { WaitNamedPipeW(PCWSTR(name.as_ptr()), BUSY_WAIT_MS) }.as_bool() {
        tracing::debug!("the Virtual-Display-Driver pipe stayed busy");
    }
}

fn drain(pipe: &OwnedHandle) {
    let mut buffer = [0_u8; READ_CHUNK];
    let mut read = 0;
    while unsafe { ReadFile(pipe.get(), Some(&mut buffer), Some(&raw mut read), None) }.is_ok() {}
}
