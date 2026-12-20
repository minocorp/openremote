use std::marker::PhantomData;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::error::{OsContext, WindowsError};

#[derive(Debug)]
pub(crate) struct Apartment(PhantomData<*const ()>);

impl Apartment {
    pub(crate) fn enter() -> Result<Self, WindowsError> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .os("CoInitializeEx")?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}
