use std::{ffi::c_void, mem::size_of};

use openremote_media::CallError;
use windows::{
    Win32::{
        Security::Authentication::Identity::SendSAS,
        System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW},
    },
    core::w,
};

use super::sas_policy::services_may_send_sas;

pub fn send_secure_attention() -> Result<(), CallError> {
    if !services_may_send_sas(software_sas_generation()) {
        return Err(CallError::PermissionDenied);
    }
    unsafe { SendSAS(false) };
    Ok(())
}

fn software_sas_generation() -> Option<u32> {
    let mut value = 0_u32;
    let mut size = u32::try_from(size_of::<u32>()).ok()?;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System"),
            w!("SoftwareSASGeneration"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast::<c_void>()),
            Some(&raw mut size),
        )
    }
    .ok()
    .ok()?;
    Some(value)
}
