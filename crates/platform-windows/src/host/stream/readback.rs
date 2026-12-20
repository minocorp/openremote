use openremote_media::{Rect, RefineTile, refine};
use windows::Win32::Graphics::{
    Direct3D11::{
        D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC,
        D3D11_USAGE_STAGING, ID3D11Texture2D,
    },
    Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
};

use crate::{
    error::{OsContext, WindowsError},
    gpu::{Gpu, SharedTexture},
    host::tiles::{bgra_to_rgba, clip},
};

pub(super) fn read_tiles(gpu: &Gpu, source: &SharedTexture, rects: &[Rect]) -> Vec<RefineTile> {
    rects
        .iter()
        .filter_map(|rect| clip(*rect, source.size))
        .filter_map(|rect| match read_tile(gpu, source, rect) {
            Ok(tile) => Some(tile),
            Err(error) => {
                tracing::warn!(%error, ?rect, "could not read a refine tile");
                None
            }
        })
        .collect()
}

fn read_tile(gpu: &Gpu, source: &SharedTexture, rect: Rect) -> Result<RefineTile, WindowsError> {
    let staging = staging_texture(gpu, rect)?;
    let region = D3D11_BOX {
        left: rect.x,
        top: rect.y,
        front: 0,
        right: rect.right(),
        bottom: rect.bottom(),
        back: 1,
    };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    let rgba = unsafe {
        gpu.context
            .CopySubresourceRegion(&staging, 0, 0, 0, 0, &source.texture, 0, Some(&raw const region));
        gpu.context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))
            .os("ID3D11DeviceContext::Map")?;
        let pitch = usize::try_from(mapped.RowPitch).unwrap_or(0);
        let length = pitch * usize::try_from(rect.h).unwrap_or(0);
        let rows = std::slice::from_raw_parts(mapped.pData.cast::<u8>().cast_const(), length);
        let rgba = bgra_to_rgba(rows, pitch, rect.w, rect.h);
        gpu.context.Unmap(&staging, 0);
        rgba
    }
    .ok_or(WindowsError::Unavailable("tile pixels"))?;
    let qoi = refine::encode(rect, &rgba).map_err(|_| WindowsError::Unavailable("a compressed tile"))?;
    Ok(RefineTile { rect, qoi })
}

fn staging_texture(gpu: &Gpu, rect: Rect) -> Result<ID3D11Texture2D, WindowsError> {
    let description = D3D11_TEXTURE2D_DESC {
        Width: rect.w,
        Height: rect.h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe {
        gpu.device
            .CreateTexture2D(&raw const description, None, Some(&raw mut texture))
    }
    .os("ID3D11Device::CreateTexture2D")?;
    texture.ok_or(WindowsError::Unavailable("a staging texture"))
}
