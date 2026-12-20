use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS,
    DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIDevice, IDXGIFactory6,
};
use windows_core::Interface;

use crate::{
    error::{OsContext, WindowsError},
    gpu::vendor::{Vendor, adapter_identity},
    win::wide::from_wide,
};

#[derive(Debug, Clone)]
pub(crate) struct Adapter {
    pub(crate) dxgi: IDXGIAdapter1,
    pub(crate) vendor: Vendor,
    pub(crate) description: String,
    pub(crate) driver_version: u64,
    pub(crate) software: bool,
}

impl Adapter {
    pub(crate) fn new(dxgi: IDXGIAdapter1) -> Result<Self, WindowsError> {
        let description = unsafe { dxgi.GetDesc1() }.os("IDXGIAdapter1::GetDesc1")?;
        let driver_version =
            unsafe { dxgi.CheckInterfaceSupport(&IDXGIDevice::IID) }.map_or(0, i64::cast_unsigned);
        let software = description.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned() != 0;
        let vendor = Vendor::from_pci_id(description.VendorId);
        Ok(Self {
            dxgi,
            vendor,
            description: from_wide(&description.Description),
            driver_version,
            software: software || vendor == Vendor::Microsoft,
        })
    }

    pub(crate) fn preferred() -> Result<Self, WindowsError> {
        let factory = factory()?;
        (0..)
            .map_while(|index| {
                unsafe {
                    factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                        index,
                        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                    )
                }
                .ok()
            })
            .filter_map(|adapter| Self::new(adapter).ok())
            .find(|adapter| !adapter.software)
            .ok_or(WindowsError::Unavailable("a hardware GPU"))
    }

    pub(crate) fn identity(&self) -> String {
        adapter_identity(&self.description, self.driver_version)
    }
}

pub(crate) fn factory() -> Result<IDXGIFactory6, WindowsError> {
    unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }.os("CreateDXGIFactory2")
}
