#![allow(unsafe_code)]

use std::{
    ffi::{c_char, c_void},
    ptr::{self, NonNull},
    sync::Arc,
};

use ffmpeg_sys_next as ff;
use libloading::Library;
use openremote_media::{Chroma, Codec, Size};
use vulkanalia::{
    loader::LIBRARY,
    prelude::v1_3::*,
    vk::{self, KhrVideoQueueExtensionInstanceCommands},
};

use super::{
    ffmpeg::{HardwareDevice, Keep, contents, failure},
    profile,
};
use crate::{
    error::LinuxError,
    viewer::gpu::{Gpu, QueueLock},
};

const FEATURES_2: ff::VkStructureType = 1_000_059_000;

pub(crate) fn device(gpu: &Arc<Gpu>) -> Result<HardwareDevice, LinuxError> {
    let decode = gpu
        .video_family
        .ok_or(LinuxError::Unavailable("a Vulkan video decode queue"))?;
    let library = unsafe { Library::new(LIBRARY) }.map_err(|_| LinuxError::Unavailable("Vulkan"))?;
    let get_proc_addr = *unsafe { library.get::<ff::PFN_vkGetInstanceProcAddr>(b"vkGetInstanceProcAddr\0") }
        .map_err(|_| LinuxError::Unavailable("vkGetInstanceProcAddr"))?;
    let names: Vec<*const c_char> = gpu.extensions.iter().map(|name| name.as_ptr()).collect();
    let reference =
        NonNull::new(unsafe { ff::av_hwdevice_ctx_alloc(ff::AVHWDeviceType::AV_HWDEVICE_TYPE_VULKAN) })
            .ok_or(LinuxError::Unavailable("a Vulkan hardware device context"))?;
    let extensions = (names.as_ptr(), i32::try_from(names.len()).unwrap_or(0));
    let device = HardwareDevice::new(
        reference,
        Keep::Vulkan {
            _names: names,
            _library: library,
            _gpu: Arc::clone(gpu),
        },
    );
    let family = i32::try_from(gpu.family).map_err(|_| LinuxError::Unavailable("a queue family"))?;
    let decode = i32::try_from(decode).map_err(|_| LinuxError::Unavailable("a queue family"))?;
    unsafe {
        let context = contents::<ff::AVHWDeviceContext>((*reference.as_ptr()).data);
        let hwctx = (*context).hwctx.cast::<ff::AVVulkanDeviceContext>();
        (*hwctx).get_proc_addr = get_proc_addr;
        (*hwctx).inst = ptr::with_exposed_provenance_mut(gpu.instance.handle().as_raw());
        (*hwctx).phys_dev = ptr::with_exposed_provenance_mut(gpu.physical.as_raw());
        (*hwctx).act_dev = ptr::with_exposed_provenance_mut(gpu.device.handle().as_raw());
        (*hwctx).device_features.sType = FEATURES_2;
        (*hwctx).enabled_dev_extensions = extensions.0;
        (*hwctx).nb_enabled_dev_extensions = extensions.1;
        (*hwctx).queue_family_index = family;
        (*hwctx).nb_graphics_queues = 1;
        (*hwctx).queue_family_comp_index = family;
        (*hwctx).nb_comp_queues = 1;
        (*hwctx).queue_family_tx_index = family;
        (*hwctx).nb_tx_queues = 1;
        (*hwctx).queue_family_decode_index = decode;
        (*hwctx).nb_decode_queues = 1;
        (*hwctx).queue_family_encode_index = -1;
        (*hwctx).nb_encode_queues = 0;
        (*hwctx).lock_queue = Some(lock_queue);
        (*hwctx).unlock_queue = Some(unlock_queue);
        (*context).user_opaque = ptr::from_ref(&gpu.queue_lock).cast_mut().cast::<c_void>();
    }
    let initialised = unsafe { ff::av_hwdevice_ctx_init(reference.as_ptr()) };
    if initialised < 0 {
        return Err(failure("preparing Vulkan video decoding", initialised));
    }
    Ok(device)
}

unsafe extern "C" fn lock_queue(context: *mut ff::AVHWDeviceContext, _family: u32, _index: u32) {
    if let Some(lock) = unsafe { queue_lock(context) } {
        lock.acquire();
    }
}

unsafe extern "C" fn unlock_queue(context: *mut ff::AVHWDeviceContext, _family: u32, _index: u32) {
    if let Some(lock) = unsafe { queue_lock(context) } {
        lock.release();
    }
}

unsafe fn queue_lock<'a>(context: *mut ff::AVHWDeviceContext) -> Option<&'a QueueLock> {
    let context = unsafe { context.as_ref() }?;
    unsafe { context.user_opaque.cast::<QueueLock>().as_ref() }
}

pub(crate) fn limit(gpu: &Gpu, codec: Codec, chroma: Chroma, bit_depth: u8, probe: Size) -> Option<Size> {
    gpu.video_family?;
    let wanted = profile::vulkan(codec, chroma, bit_depth)?;
    let mut h264 = vk::VideoDecodeH264ProfileInfoKHR::builder()
        .std_profile_idc(vk::video::StdVideoH264ProfileIdc(wanted.idc))
        .picture_layout(vk::VideoDecodeH264PictureLayoutFlagsKHR::PROGRESSIVE);
    let mut h265 = vk::VideoDecodeH265ProfileInfoKHR::builder()
        .std_profile_idc(vk::video::StdVideoH265ProfileIdc(wanted.idc));
    let base = vk::VideoProfileInfoKHR::builder()
        .video_codec_operation(wanted.operation)
        .chroma_subsampling(wanted.subsampling)
        .luma_bit_depth(wanted.depth)
        .chroma_bit_depth(wanted.depth);
    let video_profile = if wanted.operation == vk::VideoCodecOperationFlagsKHR::DECODE_H264 {
        base.push_next(&mut h264)
    } else {
        base.push_next(&mut h265)
    };
    let mut h264_caps = vk::VideoDecodeH264CapabilitiesKHR::builder();
    let mut h265_caps = vk::VideoDecodeH265CapabilitiesKHR::builder();
    let mut decode_caps = vk::VideoDecodeCapabilitiesKHR::builder();
    let base_caps = vk::VideoCapabilitiesKHR::builder().push_next(&mut decode_caps);
    let mut caps = if wanted.operation == vk::VideoCodecOperationFlagsKHR::DECODE_H264 {
        base_caps.push_next(&mut h264_caps)
    } else {
        base_caps.push_next(&mut h265_caps)
    };
    unsafe {
        gpu.instance
            .get_physical_device_video_capabilities_khr(gpu.physical, &video_profile, &mut caps)
    }
    .ok()?;
    let extent = |value: vk::Extent2D| Size::new(value.width, value.height);
    profile::limit(
        extent(caps.min_coded_extent),
        extent(caps.max_coded_extent),
        probe,
    )
}
