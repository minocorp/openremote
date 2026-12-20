use std::thread;

use windows::Win32::{
    Foundation::HANDLE, Security::ImpersonateLoggedOnUser, System::RemoteDesktop::WTSQueryUserToken,
};

use super::query::preferred_languages;
use crate::{
    error::{OsContext, WindowsError},
    win::handle::OwnedHandle,
};

pub fn session_user_languages(session: u32) -> Result<Vec<String>, WindowsError> {
    match signed_in_user(session) {
        Ok(user) => languages_read_as(&user),
        Err(error) => {
            tracing::debug!(%error, session, "nobody is signed in to the session; the system languages apply");
            preferred_languages()
        }
    }
}

fn signed_in_user(session: u32) -> Result<OwnedHandle, WindowsError> {
    let mut token = HANDLE::default();
    unsafe { WTSQueryUserToken(session, &raw mut token) }.os("WTSQueryUserToken")?;
    Ok(OwnedHandle::new(token))
}

fn languages_read_as(user: &OwnedHandle) -> Result<Vec<String>, WindowsError> {
    thread::scope(|scope| {
        scope
            .spawn(|| impersonate_until_this_thread_ends(user).and_then(|()| preferred_languages()))
            .join()
            .unwrap_or(Err(WindowsError::Unavailable("the session user's languages")))
    })
}

fn impersonate_until_this_thread_ends(user: &OwnedHandle) -> Result<(), WindowsError> {
    unsafe { ImpersonateLoggedOnUser(user.get()) }.os("ImpersonateLoggedOnUser")
}
