#![allow(unsafe_code)]

use std::{ffi::CString, ptr::NonNull};

use ffmpeg_sys_next as ff;
use openremote_media::{Chroma, Codec, Size};

use super::{
    ffmpeg::{Frame, HardwareDevice, Keep, failure},
    profile, va,
};
use crate::{error::LinuxError, viewer::gpu::Gpu};

pub(crate) fn render_node(gpu: &Gpu) -> Option<String> {
    gpu.imports_foreign
        .then_some(gpu.render_node)
        .flatten()
        .map(|minor| format!("/dev/dri/renderD{minor}"))
}

pub(crate) fn device(gpu: &Gpu) -> Result<HardwareDevice, LinuxError> {
    let node = render_node(gpu).ok_or(LinuxError::Unavailable("a render node to import VA-API surfaces"))?;
    let path = CString::new(node).map_err(|_| LinuxError::Unavailable("a render node path"))?;
    let mut reference = std::ptr::null_mut();
    let created = unsafe {
        ff::av_hwdevice_ctx_create(
            &raw mut reference,
            ff::AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
            path.as_ptr(),
            std::ptr::null_mut(),
            0,
        )
    };
    let reference = NonNull::new(reference).filter(|_| created >= 0);
    reference
        .map(|reference| HardwareDevice::new(reference, Keep::Nothing))
        .ok_or_else(|| failure("opening VA-API", created))
}

pub(crate) fn map(source: &ff::AVFrame, target: Frame) -> Result<Frame, LinuxError> {
    let mapped = unsafe {
        (*target.as_ptr()).format = ff::AVPixelFormat::AV_PIX_FMT_DRM_PRIME as i32;
        ff::av_hwframe_map(target.as_ptr(), source, ff::AV_HWFRAME_MAP_READ as i32)
    };
    if mapped < 0 {
        return Err(failure("exporting a VA-API surface", mapped));
    }
    Ok(target)
}

pub(crate) fn limit(gpu: &Gpu, codec: Codec, chroma: Chroma, bit_depth: u8, probe: Size) -> Option<Size> {
    let node = render_node(gpu)?;
    let wanted = profile::va(codec, chroma, bit_depth)?;
    let display = va::Display::open(&node).ok()?;
    let (min, max) = display.decode_extent(wanted)?;
    profile::limit(min, max, probe)
}
