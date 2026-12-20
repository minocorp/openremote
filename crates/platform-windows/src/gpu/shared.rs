use std::sync::atomic::{AtomicU64, Ordering};

use openremote_media::Size;
use windows::Win32::{
    Foundation::GENERIC_ALL,
    Graphics::{
        Direct3D11::{
            D3D11_BIND_FLAG, D3D11_FENCE_FLAG_SHARED, D3D11_RESOURCE_MISC_SHARED,
            D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
            ID3D11DeviceContext4, ID3D11Fence, ID3D11Texture2D,
        },
        Direct3D12::{ID3D12Device, ID3D12Fence, ID3D12Resource},
        Dxgi::{
            Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC},
            DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, IDXGIResource1,
        },
    },
};
use windows_core::Interface;

use crate::{
    error::{OsContext, WindowsError},
    gpu::Gpu,
    win::handle::OwnedHandle,
};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug)]
pub(crate) struct SharedTexture {
    pub(crate) texture: ID3D11Texture2D,
    pub(crate) id: u64,
    pub(crate) size: Size,
    pub(crate) format: DXGI_FORMAT,
    handle: OwnedHandle,
}

impl SharedTexture {
    pub(crate) fn new(
        gpu: &Gpu,
        size: Size,
        format: DXGI_FORMAT,
        bind: D3D11_BIND_FLAG,
    ) -> Result<Self, WindowsError> {
        let description = D3D11_TEXTURE2D_DESC {
            Width: size.w,
            Height: size.h,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: bind.0.cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: (D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0 | D3D11_RESOURCE_MISC_SHARED.0).cast_unsigned(),
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        unsafe {
            gpu.device
                .CreateTexture2D(&raw const description, None, Some(&raw mut texture))
        }
        .os("ID3D11Device::CreateTexture2D")?;
        let texture = texture.ok_or(WindowsError::Unavailable("a shared texture"))?;
        let resource: IDXGIResource1 = texture.cast().os("IDXGIResource1")?;
        let handle = unsafe {
            resource.CreateSharedHandle(
                None,
                (DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE).0,
                None,
            )
        }
        .os("IDXGIResource1::CreateSharedHandle")?;
        Ok(Self {
            texture,
            id: next_id(),
            size,
            format,
            handle: OwnedHandle::new(handle),
        })
    }

    pub(crate) fn open_in(&self, device: &ID3D12Device) -> Result<ID3D12Resource, WindowsError> {
        let mut resource: Option<ID3D12Resource> = None;
        unsafe { device.OpenSharedHandle(self.handle.get(), &raw mut resource) }
            .os("ID3D12Device::OpenSharedHandle")?;
        resource.ok_or(WindowsError::Unavailable("a shared texture"))
    }
}

#[derive(Debug)]
pub(crate) struct SharedFence {
    pub(crate) fence: ID3D11Fence,
    pub(crate) id: u64,
    handle: OwnedHandle,
    last: AtomicU64,
}

impl SharedFence {
    pub(crate) fn new(gpu: &Gpu) -> Result<Self, WindowsError> {
        let mut fence: Option<ID3D11Fence> = None;
        unsafe { gpu.device.CreateFence(0, D3D11_FENCE_FLAG_SHARED, &raw mut fence) }
            .os("ID3D11Device5::CreateFence")?;
        let fence = fence.ok_or(WindowsError::Unavailable("a shared fence"))?;
        let handle = unsafe { fence.CreateSharedHandle(None, GENERIC_ALL.0, None) }
            .os("ID3D11Fence::CreateSharedHandle")?;
        Ok(Self {
            fence,
            id: next_id(),
            handle: OwnedHandle::new(handle),
            last: AtomicU64::new(0),
        })
    }

    pub(crate) fn signal(&self, context: &ID3D11DeviceContext4) -> Result<u64, WindowsError> {
        let value = self.last.fetch_add(1, Ordering::AcqRel) + 1;
        unsafe { context.Signal(&self.fence, value) }.os("ID3D11DeviceContext4::Signal")?;
        Ok(value)
    }

    pub(crate) fn open_in(&self, device: &ID3D12Device) -> Result<ID3D12Fence, WindowsError> {
        let mut fence: Option<ID3D12Fence> = None;
        unsafe { device.OpenSharedHandle(self.handle.get(), &raw mut fence) }
            .os("ID3D12Device::OpenSharedHandle")?;
        fence.ok_or(WindowsError::Unavailable("a shared fence"))
    }
}
