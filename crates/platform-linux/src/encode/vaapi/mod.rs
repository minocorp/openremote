mod api;
mod encoder;
mod format;
mod gop;
mod params;
#[path = "../../generated/va.rs"]
mod sys;

use super::{
    EncoderConfig, VideoEncoder,
    choice::{RenderNode, vaapi_identity},
};
use crate::error::LinuxError;

pub(super) fn open(config: EncoderConfig, node: &RenderNode) -> Result<Box<dyn VideoEncoder>, LinuxError> {
    Ok(Box::new(encoder::VaapiEncoder::open(config, node)?))
}

pub(super) fn identity(node: &RenderNode) -> Option<String> {
    let va = api::Va::open(&node.path).ok()?;
    Some(vaapi_identity(node, &va.vendor()))
}
