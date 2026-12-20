use std::{
    cell::Cell,
    ffi::c_void,
    thread::{self, JoinHandle},
};

use windows::{
    Win32::{
        Foundation::HANDLE,
        System::Threading::{AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW},
    },
    core::{PCWSTR, w},
};

use crate::error::WindowsError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaTask {
    Capture,
    Playback,
    Audio,
}

impl MediaTask {
    fn name(self) -> PCWSTR {
        match self {
            Self::Capture => w!("Capture"),
            Self::Playback => w!("Playback"),
            Self::Audio => w!("Audio"),
        }
    }
}

pub(crate) fn spawn_media<F, T>(name: &str, task: MediaTask, body: F) -> Result<JoinHandle<T>, WindowsError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let _registration = Registration::join(task);
            body()
        })
        .map_err(|_| WindowsError::Unavailable("a media thread"))
}

pub(crate) fn join_current_thread(task: MediaTask) {
    thread_local! {
        static JOINED: Cell<bool> = const { Cell::new(false) };
    }
    JOINED.with(|joined| {
        if !joined.replace(true) {
            std::mem::forget(Registration::join(task));
        }
    });
}

struct Registration(usize);

impl Registration {
    fn join(task: MediaTask) -> Option<Self> {
        let mut index = 0_u32;
        unsafe { AvSetMmThreadCharacteristicsW(task.name(), &raw mut index) }
            .ok()
            .map(|handle| Self(handle.0.expose_provenance()))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let handle = HANDLE(std::ptr::with_exposed_provenance_mut::<c_void>(self.0));
        unsafe { AvRevertMmThreadCharacteristics(handle) }.ok();
    }
}
