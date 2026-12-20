use std::sync::OnceLock;

use windows::{
    Win32::{
        Foundation::HMODULE,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{PCSTR, s, w},
};

use super::abi::{self, Factory, InitFn, QueryVersionFn};
use crate::error::{OsContext, WindowsError};

static FACTORY: OnceLock<Option<usize>> = OnceLock::new();

pub(super) fn factory() -> Result<*mut Factory, WindowsError> {
    FACTORY
        .get_or_init(|| {
            load()
                .inspect_err(|error| tracing::debug!(?error, "the AMF runtime did not load"))
                .ok()
                .map(<*mut Factory>::expose_provenance)
        })
        .map(std::ptr::with_exposed_provenance_mut)
        .ok_or(WindowsError::Unavailable("the AMF runtime"))
}

fn load() -> Result<*mut Factory, WindowsError> {
    let module = unsafe { LoadLibraryExW(w!("amfrt64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .os("LoadLibraryExW")?;
    let query_version = query_version_fn(module)?;
    let init = init_fn(module)?;
    let runtime = runtime_version(query_version)?;
    initialize(init, abi::requested_version(runtime))
}

fn export(module: HMODULE, name: PCSTR) -> Result<unsafe extern "system" fn() -> isize, WindowsError> {
    unsafe { GetProcAddress(module, name) }.ok_or(WindowsError::Unavailable("an AMF runtime export"))
}

fn query_version_fn(module: HMODULE) -> Result<QueryVersionFn, WindowsError> {
    let export = export(module, s!("AMFQueryVersion"))?;
    Ok(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryVersionFn>(export) })
}

fn init_fn(module: HMODULE) -> Result<InitFn, WindowsError> {
    let export = export(module, s!("AMFInit"))?;
    Ok(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, InitFn>(export) })
}

fn runtime_version(query_version: QueryVersionFn) -> Result<u64, WindowsError> {
    let mut version = 0;
    abi::check(unsafe { query_version(&raw mut version) }, "AMFQueryVersion")?;
    Ok(version)
}

fn initialize(init: InitFn, version: u64) -> Result<*mut Factory, WindowsError> {
    let mut factory = std::ptr::null_mut();
    abi::check(unsafe { init(version, &raw mut factory) }, "AMFInit")?;
    if factory.is_null() {
        return Err(WindowsError::Unavailable("the AMF factory"));
    }
    Ok(factory)
}
