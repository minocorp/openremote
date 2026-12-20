mod api;
mod config;
mod cuda;
mod egl;
mod encoder;
mod format;
mod scale;
#[path = "../../generated/nvenc.rs"]
mod sys;

use std::fs;

use super::{
    EncoderConfig, VideoEncoder,
    choice::{RenderNode, nvenc_identity},
};
use crate::error::LinuxError;

const DRIVER_VERSION_FILE: &str = "/sys/module/nvidia/version";

pub(super) fn open(config: EncoderConfig, node: &RenderNode) -> Result<Box<dyn VideoEncoder>, LinuxError> {
    Ok(Box::new(encoder::NvencEncoder::open(config, node)?))
}

pub(super) fn identity(node: &RenderNode) -> Option<String> {
    let version = fs::read_to_string(DRIVER_VERSION_FILE).ok()?;
    Some(nvenc_identity(node, &version))
}
