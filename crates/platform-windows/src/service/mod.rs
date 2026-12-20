use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Security::{
    DuplicateTokenEx, SecurityImpersonation, SetTokenInformation, TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT,
    TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY, TokenPrimary, TokenSessionId,
};
use windows::Win32::System::RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessAsUserW, GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess,
    INFINITE, OpenProcessToken, PROCESS_INFORMATION, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows_core::{PCWSTR, PWSTR};

use crate::error::{OsContext, WindowsError};
use crate::win::handle::OwnedHandle;
use crate::win::wide::wide;

const NO_CONSOLE_SESSION: u32 = u32::MAX;
const INTERACTIVE_DESKTOP: &str = "winsta0\\default";
const AGENT_COMMAND: &str = "agent";
const STOPPED_BY_SERVICE: u32 = 1;
const AGENT_TOKEN_ACCESS: TOKEN_ACCESS_MASK = TOKEN_ACCESS_MASK(
    TOKEN_ASSIGN_PRIMARY.0
        | TOKEN_DUPLICATE.0
        | TOKEN_QUERY.0
        | TOKEN_ADJUST_DEFAULT.0
        | TOKEN_ADJUST_SESSIONID.0,
);

pub fn active_console_session() -> Option<u32> {
    let session = unsafe { WTSGetActiveConsoleSessionId() };
    (session != NO_CONSOLE_SESSION).then_some(session)
}

pub fn current_session() -> Result<u32, WindowsError> {
    let mut session = 0;
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &raw mut session) }.os("ProcessIdToSessionId")?;
    Ok(session)
}

#[derive(Debug)]
pub struct AgentProcess {
    process: Arc<OwnedHandle>,
    _thread: OwnedHandle,
}

impl AgentProcess {
    pub async fn exited(&self) -> Result<u32, WindowsError> {
        let process = Arc::clone(&self.process);
        tokio::task::spawn_blocking(move || exit_code(&process))
            .await
            .unwrap_or(Err(WindowsError::Unavailable("the agent process exit code")))
    }
}

impl Drop for AgentProcess {
    fn drop(&mut self) {
        unsafe { TerminateProcess(self.process.get(), STOPPED_BY_SERVICE) }.ok();
    }
}

pub fn launch_agent(program: &Path, session: u32) -> Result<AgentProcess, WindowsError> {
    let token = token_for_session(session)?;
    let application = wide(&program.to_string_lossy());
    let mut command_line = wide(&agent_command_line(program));
    let mut desktop = wide(INTERACTIVE_DESKTOP);
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>()).unwrap_or(0),
        lpDesktop: PWSTR(desktop.as_mut_ptr()),
        ..STARTUPINFOW::default()
    };
    let mut started = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessAsUserW(
            Some(token.get()),
            PCWSTR(application.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            PCWSTR::null(),
            &raw const startup,
            &raw mut started,
        )
    }
    .os("CreateProcessAsUserW")?;
    Ok(AgentProcess {
        process: Arc::new(OwnedHandle::new(started.hProcess)),
        _thread: OwnedHandle::new(started.hThread),
    })
}

fn exit_code(process: &OwnedHandle) -> Result<u32, WindowsError> {
    if unsafe { WaitForSingleObject(process.get(), INFINITE) } != WAIT_OBJECT_0 {
        return Err(WindowsError::Os {
            call: "WaitForSingleObject",
            code: windows_core::Error::from_thread().code().0,
        });
    }
    let mut code = 0;
    unsafe { GetExitCodeProcess(process.get(), &raw mut code) }.os("GetExitCodeProcess")?;
    Ok(code)
}

fn token_for_session(session: u32) -> Result<OwnedHandle, WindowsError> {
    let mut own = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE, &raw mut own) }.os("OpenProcessToken")?;
    let own = OwnedHandle::new(own);
    let mut duplicate = HANDLE::default();
    unsafe {
        DuplicateTokenEx(
            own.get(),
            AGENT_TOKEN_ACCESS,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &raw mut duplicate,
        )
    }
    .os("DuplicateTokenEx")?;
    let duplicate = OwnedHandle::new(duplicate);
    unsafe {
        SetTokenInformation(
            duplicate.get(),
            TokenSessionId,
            (&raw const session).cast::<c_void>(),
            u32::try_from(size_of::<u32>()).unwrap_or(0),
        )
    }
    .os("SetTokenInformation")?;
    Ok(duplicate)
}

fn agent_command_line(program: &Path) -> String {
    format!("\"{}\" {AGENT_COMMAND}", program.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_command_line_quotes_the_program_and_names_the_agent_mode() {
        assert_eq!(
            agent_command_line(Path::new(r"C:\Program Files\OpenRemote\openremote-hostd.exe")),
            r#""C:\Program Files\OpenRemote\openremote-hostd.exe" agent"#
        );
    }
}
