use std::future::{Future, ready};
use std::io;
use std::mem;
use std::os::windows::io::AsRawHandle;

use openremote_ipc::{Access, Caller, IpcListener, Refusal};
use tokio::net::windows::named_pipe::{NamedPipeServer, PipeMode, ServerOptions};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Pipes::GetNamedPipeClientSessionId;
use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;

use super::policy::{authorize, client_vanished};
use super::stream::PipeStream;
use crate::common::security::SecurityDescriptor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Required {
    ActiveConsole,
    Session(u32),
}

impl Required {
    fn session(self) -> u32 {
        match self {
            Self::ActiveConsole => unsafe { WTSGetActiveConsoleSessionId() },
            Self::Session(session) => session,
        }
    }
}

#[derive(Debug)]
pub struct PipeListener {
    name: String,
    sddl: &'static str,
    required: Required,
    pending: NamedPipeServer,
}

impl PipeListener {
    pub(crate) fn bind(name: String, sddl: &'static str, required: Required) -> io::Result<Self> {
        let pending = create(&name, sddl, true)?;
        Ok(Self {
            name,
            sddl,
            required,
            pending,
        })
    }
}

impl IpcListener for PipeListener {
    type Stream = PipeStream;
    type Caller = PipeCaller;

    async fn accept(&mut self) -> io::Result<(PipeStream, PipeCaller)> {
        loop {
            let connected = self.pending.connect().await;
            let next = create(&self.name, self.sddl, false)?;
            let current = mem::replace(&mut self.pending, next);
            match connected {
                Ok(()) => {
                    let caller = PipeCaller {
                        client: client_session(&current),
                        required: self.required,
                    };
                    return Ok((PipeStream::server(current), caller));
                }
                Err(error) if client_vanished(&error) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipeCaller {
    client: Option<u32>,
    required: Required,
}

impl Caller for PipeCaller {
    fn authorize(&self, access: Access) -> impl Future<Output = Result<(), Refusal>> + Send {
        ready(authorize(access, self.client, self.required.session()))
    }
}

fn create(name: &str, sddl: &str, first: bool) -> io::Result<NamedPipeServer> {
    let descriptor = SecurityDescriptor::from_sddl(sddl).map_err(io::Error::other)?;
    let mut attributes = descriptor.attributes();
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .pipe_mode(PipeMode::Byte);
    unsafe { options.create_with_security_attributes_raw(name, (&raw mut attributes).cast()) }
}

fn client_session(server: &NamedPipeServer) -> Option<u32> {
    let mut session = 0;
    unsafe { GetNamedPipeClientSessionId(HANDLE(server.as_raw_handle()), &raw mut session) }
        .ok()
        .map(|()| session)
}
