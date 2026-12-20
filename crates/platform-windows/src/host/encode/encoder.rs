use std::sync::Arc;

use openremote_media::{Chroma, Codec, ColorSpace, Rect, Size};

use crate::host::encode::{amf, d3d12, engine::Engine, ltr::FramePlan};
use crate::{
    error::WindowsError,
    gpu::{Gpu, SharedFence, SharedTexture},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EncoderConfig {
    pub(crate) codec: Codec,
    pub(crate) chroma: Chroma,
    pub(crate) bit_depth: u8,
    pub(crate) size: Size,
    pub(crate) fps: u32,
    pub(crate) bitrate: u32,
    pub(crate) ltr: bool,
    pub(crate) color: ColorSpace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EncodeLimits {
    pub(crate) max: Size,
    pub(crate) ltr: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct CapturedFrame {
    pub(crate) texture: Arc<SharedTexture>,
    pub(crate) fence: Arc<SharedFence>,
    pub(crate) fence_value: u64,
    pub(crate) capture_us: u64,
    pub(crate) dirty: Vec<Rect>,
}

pub(crate) trait VideoEncoder: Send {
    fn encode(&mut self, frame: &CapturedFrame, plan: FramePlan) -> Result<Vec<u8>, WindowsError>;
    fn set_bitrate(&mut self, bps: u32);
    fn set_fps(&mut self, fps: u32);
}

pub(crate) fn limits(gpu: &Gpu, codec: Codec, chroma: Chroma, bit_depth: u8) -> Option<EncodeLimits> {
    match Engine::for_vendor(gpu.adapter.vendor) {
        Engine::D3d12 => d3d12::limits(gpu, codec, chroma, bit_depth),
        Engine::Amf => amf::limits(gpu, codec, chroma, bit_depth),
    }
}

pub(crate) fn open(gpu: &Gpu, config: &EncoderConfig) -> Result<Box<dyn VideoEncoder>, WindowsError> {
    match Engine::for_vendor(gpu.adapter.vendor) {
        Engine::D3d12 => d3d12::open(gpu, config),
        Engine::Amf => amf::open(gpu, config),
    }
}
