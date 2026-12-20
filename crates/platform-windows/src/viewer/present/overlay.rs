use openremote_media::{Rect, Size};
use windows::Win32::Graphics::{
    Direct3D12::{
        D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
        D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATES, ID3D12Device, ID3D12GraphicsCommandList,
        ID3D12Resource,
    },
    Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM},
};

use crate::{
    error::WindowsError,
    viewer::present::{pixels::row_pitch, resources},
};

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const TRANSPARENT: [f32; 4] = [0.0; 4];

#[derive(Debug)]
pub(crate) enum OverlayChange {
    Clear(Rect),
    Refine(Rect, Vec<u8>),
}

#[derive(Debug)]
pub(crate) struct Overlay {
    texture: ID3D12Resource,
    extent: Size,
    state: D3D12_RESOURCE_STATES,
    cleared: bool,
}

impl Overlay {
    pub(crate) fn new(device: &ID3D12Device, extent: Size) -> Result<Self, WindowsError> {
        Ok(Self {
            texture: resources::render_target(device, extent, FORMAT, TRANSPARENT)?,
            extent,
            state: D3D12_RESOURCE_STATE_RENDER_TARGET,
            cleared: false,
        })
    }

    pub(crate) const fn extent(&self) -> Size {
        self.extent
    }

    pub(crate) const fn texture(&self) -> &ID3D12Resource {
        &self.texture
    }

    pub(crate) fn into_texture(self) -> ID3D12Resource {
        self.texture
    }

    pub(crate) fn apply(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        view: D3D12_CPU_DESCRIPTOR_HANDLE,
        changes: &[OverlayChange],
        keep: &mut Vec<ID3D12Resource>,
    ) -> Result<(), WindowsError> {
        if !self.cleared {
            self.enter(list, D3D12_RESOURCE_STATE_RENDER_TARGET);
            unsafe { list.ClearRenderTargetView(view, &TRANSPARENT, None) };
            self.cleared = true;
        }
        for change in changes {
            match change {
                OverlayChange::Clear(rect) => {
                    self.enter(list, D3D12_RESOURCE_STATE_RENDER_TARGET);
                    unsafe {
                        list.ClearRenderTargetView(view, &TRANSPARENT, Some(&[resources::rect(*rect)]));
                    }
                }
                OverlayChange::Refine(rect, rgba) => {
                    let staging = staged(device, *rect, rgba)?;
                    self.enter(list, D3D12_RESOURCE_STATE_COPY_DEST);
                    let source =
                        resources::rows(&staging, FORMAT, Size::new(rect.w, rect.h), row_pitch(rect.w));
                    resources::copy(
                        list,
                        &resources::subresource(&self.texture),
                        (rect.x, rect.y),
                        &source,
                    );
                    keep.push(staging);
                }
            }
        }
        self.enter(list, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
        Ok(())
    }

    fn enter(&mut self, list: &ID3D12GraphicsCommandList, state: D3D12_RESOURCE_STATES) {
        resources::transition(list, &self.texture, self.state, state);
        self.state = state;
    }
}

pub(crate) fn opaque(rgba: &mut [u8]) {
    for alpha in rgba.iter_mut().skip(3).step_by(4) {
        *alpha = u8::MAX;
    }
}

fn staged(device: &ID3D12Device, rect: Rect, rgba: &[u8]) -> Result<ID3D12Resource, WindowsError> {
    let row = rect.w as usize * 4;
    let pitch = row_pitch(rect.w);
    let length = pitch as usize * rect.h as usize;
    if rgba.len() < row * rect.h as usize {
        return Err(WindowsError::Unavailable("the refine tile pixels"));
    }
    let staging = resources::buffer(
        device,
        D3D12_HEAP_TYPE_UPLOAD,
        u64::from(pitch) * u64::from(rect.h),
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )?;
    resources::write(&staging, length, |memory| {
        for (line, target) in rgba.chunks_exact(row).zip(memory.chunks_mut(pitch as usize)) {
            if let Some(target) = target.get_mut(..row) {
                target.copy_from_slice(line);
            }
        }
    })?;
    Ok(staging)
}
