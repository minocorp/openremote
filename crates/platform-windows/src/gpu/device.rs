use windows::{
    Win32::Graphics::{
        Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1},
        Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
            D3D11CreateDevice, ID3D11Device, ID3D11Device5, ID3D11DeviceContext, ID3D11DeviceContext4,
            ID3D11Multithread,
        },
        Direct3D12::{
            CLSID_D3D12SDKConfiguration, D3D12CreateDevice, D3D12GetInterface, ID3D12Device,
            ID3D12DeviceFactory, ID3D12SDKConfiguration1,
        },
    },
    core::{Interface, PCSTR, s},
};

use crate::{
    error::{OsContext, WindowsError},
    gpu::Adapter,
};

pub(crate) const AGILITY_SDK_VERSION: u32 = 716;
const AGILITY_SDK_PATH: PCSTR = s!(".\\D3D12\\");

#[derive(Debug, Clone)]
pub(crate) struct Gpu {
    pub(crate) adapter: Adapter,
    pub(crate) device: ID3D11Device5,
    pub(crate) context: ID3D11DeviceContext4,
}

impl Gpu {
    pub(crate) fn open(adapter: Adapter) -> Result<Self, WindowsError> {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        unsafe {
            D3D11CreateDevice(
                &adapter.dxgi,
                D3D_DRIVER_TYPE_UNKNOWN,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
        }
        .os("D3D11CreateDevice")?;
        let device = device.ok_or(WindowsError::Unavailable("a Direct3D 11 device"))?;
        let context = context.ok_or(WindowsError::Unavailable("a Direct3D 11 context"))?;
        let multithread: ID3D11Multithread = context.cast().os("ID3D11Multithread")?;
        let _was_protected = unsafe { multithread.SetMultithreadProtected(true) };
        Ok(Self {
            adapter,
            device: device.cast().os("ID3D11Device5")?,
            context: context.cast().os("ID3D11DeviceContext4")?,
        })
    }
}

pub(crate) fn d3d12_device(adapter: &Adapter) -> Result<ID3D12Device, WindowsError> {
    agility_device(adapter).or_else(|_| system_device(adapter))
}

fn agility_device(adapter: &Adapter) -> Result<ID3D12Device, WindowsError> {
    let mut configuration: Option<ID3D12SDKConfiguration1> = None;
    unsafe { D3D12GetInterface(&CLSID_D3D12SDKConfiguration, &raw mut configuration) }
        .os("D3D12GetInterface")?;
    let configuration = configuration.ok_or(WindowsError::Unavailable("the D3D12 SDK configuration"))?;
    let factory: ID3D12DeviceFactory =
        unsafe { configuration.CreateDeviceFactory(AGILITY_SDK_VERSION, AGILITY_SDK_PATH) }
            .os("ID3D12SDKConfiguration1::CreateDeviceFactory")?;
    let mut device: Option<ID3D12Device> = None;
    unsafe { factory.CreateDevice(&adapter.dxgi, D3D_FEATURE_LEVEL_11_0, &raw mut device) }
        .os("ID3D12DeviceFactory::CreateDevice")?;
    device.ok_or(WindowsError::Unavailable("a Direct3D 12 device"))
}

fn system_device(adapter: &Adapter) -> Result<ID3D12Device, WindowsError> {
    let mut device: Option<ID3D12Device> = None;
    unsafe { D3D12CreateDevice(&adapter.dxgi, D3D_FEATURE_LEVEL_11_0, &raw mut device) }
        .os("D3D12CreateDevice")?;
    device.ok_or(WindowsError::Unavailable("a Direct3D 12 device"))
}
