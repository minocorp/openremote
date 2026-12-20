use std::io;
use std::os::windows::io::AsRawHandle;
use std::time::Duration;

use tokio::net::windows::named_pipe::NamedPipeClient;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_SHARE_NONE, FILE_WRITE_DATA, OPEN_EXISTING,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::GetNamedPipeServerSessionId;
use windows_core::HSTRING;

use super::policy::{busy_retry, trusts_server};
use crate::WindowsError;

pub(crate) async fn open_with_retry<T>(mut open: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut waited = Duration::ZERO;
    loop {
        let error = match open() {
            Ok(pipe) => return Ok(pipe),
            Err(error) => error,
        };
        let Some(delay) = busy_retry(&error, waited) else {
            return Err(error);
        };
        tokio::time::sleep(delay).await;
        waited += delay;
    }
}

pub(crate) async fn connect_to_service(name: &str) -> io::Result<NamedPipeClient> {
    let client = open_with_retry(|| open_restricted(name)).await?;
    if trusts_server(server_session(&client)) {
        Ok(client)
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            WindowsError::AccessDenied("a pipe that the OpenRemote service did not create"),
        ))
    }
}

fn open_restricted(name: &str) -> io::Result<NamedPipeClient> {
    let handle = unsafe {
        CreateFileW(
            &HSTRING::from(name),
            (FILE_GENERIC_READ | FILE_WRITE_DATA).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            None,
        )
    }?;
    unsafe { NamedPipeClient::from_raw_handle(handle.0) }
}

fn server_session(client: &NamedPipeClient) -> Option<u32> {
    let mut session = 0;
    unsafe { GetNamedPipeServerSessionId(HANDLE(client.as_raw_handle()), &raw mut session) }
        .ok()
        .map(|()| session)
}
