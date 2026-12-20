use std::sync::Arc;

use openremote_media::{Rect, Size};
use windows::Win32::Graphics::{
    Direct3D11::{D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE},
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

use crate::{
    error::WindowsError,
    gpu::{Gpu, SharedFence, SharedTexture},
    host::encode::CapturedFrame,
};

const MAX_TEXTURES: usize = 6;

#[derive(Debug)]
pub(super) struct TexturePool {
    gpu: Gpu,
    size: Size,
    textures: Vec<Arc<SharedTexture>>,
    fence: Arc<SharedFence>,
}

impl TexturePool {
    pub(super) fn new(gpu: &Gpu, size: Size) -> Result<Self, WindowsError> {
        Ok(Self {
            gpu: gpu.clone(),
            size,
            textures: Vec::new(),
            fence: Arc::new(SharedFence::new(gpu)?),
        })
    }

    pub(super) const fn size(&self) -> Size {
        self.size
    }

    pub(super) fn vacant(&mut self) -> Result<Option<Arc<SharedTexture>>, WindowsError> {
        if let Some(free) = self
            .textures
            .iter()
            .find(|texture| Arc::strong_count(texture) == 1)
        {
            return Ok(Some(Arc::clone(free)));
        }
        if self.textures.len() >= MAX_TEXTURES {
            return Ok(None);
        }
        let texture = Arc::new(SharedTexture::new(
            &self.gpu,
            self.size,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,
        )?);
        self.textures.push(Arc::clone(&texture));
        Ok(Some(texture))
    }

    pub(super) fn publish(
        &self,
        texture: Arc<SharedTexture>,
        capture_us: u64,
        dirty: Vec<Rect>,
    ) -> Result<CapturedFrame, WindowsError> {
        let fence_value = self.fence.signal(&self.gpu.context)?;
        Ok(CapturedFrame {
            texture,
            fence: Arc::clone(&self.fence),
            fence_value,
            capture_us,
            dirty,
        })
    }
}
