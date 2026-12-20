use std::ffi::c_void;

use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;
use windows_core::{HRESULT, IUnknown, Interface, interface};

use crate::error::{OsContext, WindowsError};

#[interface("63aad0b8-7c24-40ff-85a8-640d944cc325")]
unsafe trait ISwapChainPanelNative: IUnknown {
    fn set_swap_chain(&self, swap_chain: *mut c_void) -> HRESULT;
}

pub(crate) fn attach(panel: usize, swap_chain: &IDXGISwapChain3) -> Result<(), WindowsError> {
    let raw = std::ptr::with_exposed_provenance_mut::<c_void>(panel);
    let panel = unsafe { ISwapChainPanelNative::from_raw_borrowed(&raw) }
        .ok_or(WindowsError::Unavailable("the swap chain panel"))?;
    unsafe { panel.set_swap_chain(swap_chain.as_raw()) }
        .ok()
        .os("ISwapChainPanelNative::SetSwapChain")
}
