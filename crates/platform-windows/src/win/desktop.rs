use std::ffi::c_void;

use windows::Win32::{
    Foundation::{GENERIC_ALL, HANDLE},
    System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, GetUserObjectInformationW, HDESK,
        OpenInputDesktop, SetThreadDesktop, UOI_NAME,
    },
};

use crate::{
    error::{OsContext, WindowsError},
    win::wide::from_wide,
};

const DEFAULT_DESKTOP: &str = "Default";

#[derive(Debug)]
pub(crate) struct Desktop(usize);

impl Desktop {
    pub(crate) fn input() -> Result<Self, WindowsError> {
        let desktop = unsafe {
            OpenInputDesktop(
                DESKTOP_CONTROL_FLAGS::default(),
                false,
                DESKTOP_ACCESS_FLAGS(GENERIC_ALL.0),
            )
        }
        .os("OpenInputDesktop")?;
        Ok(Self(desktop.0.expose_provenance()))
    }

    pub(crate) fn name(&self) -> Result<String, WindowsError> {
        let mut buffer = [0_u16; 64];
        let mut needed = 0_u32;
        let bytes = u32::try_from(size_of_val(&buffer)).unwrap_or(u32::MAX);
        unsafe {
            GetUserObjectInformationW(
                HANDLE(self.raw().0),
                UOI_NAME,
                Some(buffer.as_mut_ptr().cast::<c_void>()),
                bytes,
                Some(&raw mut needed),
            )
        }
        .os("GetUserObjectInformationW")?;
        Ok(from_wide(&buffer))
    }

    pub(crate) fn attach_current_thread(&self) -> Result<(), WindowsError> {
        unsafe { SetThreadDesktop(self.raw()) }.os("SetThreadDesktop")
    }

    fn raw(&self) -> HDESK {
        HDESK(std::ptr::with_exposed_provenance_mut(self.0))
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        unsafe { CloseDesktop(self.raw()) }.ok();
    }
}

pub(crate) fn input_desktop_name() -> Option<String> {
    Desktop::input().and_then(|desktop| desktop.name()).ok()
}

pub(crate) fn is_default_desktop(name: &str) -> bool {
    name.eq_ignore_ascii_case(DEFAULT_DESKTOP)
}
