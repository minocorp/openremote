#![allow(unsafe_code)]

use std::{
    mem,
    os::fd::{AsRawFd, BorrowedFd},
};

use ffmpeg_sys_next as ff;
use openremote_media::Size;
use vulkanalia::{
    Device,
    prelude::v1_3::*,
    vk::{self, KhrExternalMemoryFdExtensionDeviceCommands},
};

use super::ffmpeg::{DeviceFrame, Surface, contents};
use crate::{
    error::LinuxError,
    viewer::{
        gpu::{Gpu, Timeline, gpu_error, memory_type_index},
        render::{Renderer, SHADER_READ, TRANSFER_DST, Textures, transition},
    },
};

const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
const TRANSFER_SRC: vk::ImageLayout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;

pub(crate) fn copy(renderer: &Renderer, frame: &DeviceFrame) -> Result<(), LinuxError> {
    match frame.surface {
        Surface::Vulkan => copy_vulkan_frame(renderer, frame),
        Surface::Prime => copy_prime_frame(renderer, frame),
    }
}

fn copy_vulkan_frame(renderer: &Renderer, frame: &DeviceFrame) -> Result<(), LinuxError> {
    let raw = frame.frame.raw();
    let frames = unsafe { raw.hw_frames_ctx.as_ref() }
        .map(|buffer| contents::<ff::AVHWFramesContext>(buffer.data))
        .filter(|frames| !frames.is_null())
        .ok_or(LinuxError::Unavailable("the Vulkan frames context"))?;
    let images = contents::<ff::AVVkFrame>(raw.data[0]);
    let vulkan = unsafe { (*frames).hwctx.cast::<ff::AVVulkanFramesContext>() };
    if images.is_null() || vulkan.is_null() {
        return Err(LinuxError::Unavailable("the decoded Vulkan image"));
    }
    let (lock, unlock) = unsafe { ((*vulkan).lock_frame, (*vulkan).unlock_frame) };
    if let Some(lock) = lock {
        unsafe { lock(frames, images) };
    }
    let sent = send_vulkan_copy(renderer, images);
    if let Some(unlock) = unlock {
        unsafe { unlock(frames, images) };
    }
    sent?;
    renderer.finish()
}

fn send_vulkan_copy(renderer: &Renderer, images: *mut ff::AVVkFrame) -> Result<(), LinuxError> {
    let (image, layout, semaphore, value) = unsafe {
        (
            vk::Image::from_raw((*images).img[0]),
            vk::ImageLayout::from_raw((*images).layout[0]),
            vk::Semaphore::from_raw((*images).sem[0]),
            (*images).sem_value[0],
        )
    };
    let textures = renderer.textures();
    renderer.record(|device, command| {
        barrier(
            device,
            command,
            image,
            (layout, TRANSFER_SRC),
            (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED),
        );
        copy_planes(
            device,
            command,
            textures,
            [
                (image, vk::ImageAspectFlags::PLANE_0),
                (image, vk::ImageAspectFlags::PLANE_1),
            ],
        );
    })?;
    renderer.send(Some(Timeline {
        semaphore,
        wait: value,
        signal: value + 1,
    }))?;
    unsafe {
        (*images).sem_value[0] = value + 1;
        (*images).layout[0] = TRANSFER_SRC.as_raw();
        (*images).access[0] = vk::AccessFlags::TRANSFER_READ
            .bits()
            .try_into()
            .unwrap_or_default();
    }
    Ok(())
}

fn copy_prime_frame(renderer: &Renderer, frame: &DeviceFrame) -> Result<(), LinuxError> {
    let descriptor = unsafe { contents::<ff::AVDRMFrameDescriptor>(frame.frame.raw().data[0]).as_ref() }
        .ok_or(LinuxError::Unavailable("the exported VA-API surface"))?;
    if descriptor.nb_layers != 2 {
        return Err(LinuxError::Unavailable("this VA-API surface layout"));
    }
    let gpu = renderer.gpu();
    let textures = renderer.textures();
    let [luma_format, chroma_format] = frame.plan.formats();
    let [luma_fourcc, chroma_fourcc] = frame.plan.layer_fourccs();
    let luma = Imported::layer(gpu, descriptor, 0, (luma_fourcc, luma_format), textures.video)?;
    let chroma = Imported::layer(
        gpu,
        descriptor,
        1,
        (chroma_fourcc, chroma_format),
        textures.chroma_size,
    )?;
    let family = gpu.family;
    renderer.record(|device, command| {
        for image in [luma.image, chroma.image] {
            barrier(
                device,
                command,
                image,
                (vk::ImageLayout::PREINITIALIZED, TRANSFER_SRC),
                (vk::QUEUE_FAMILY_FOREIGN_EXT, family),
            );
        }
        copy_planes(
            device,
            command,
            textures,
            [
                (luma.image, vk::ImageAspectFlags::COLOR),
                (chroma.image, vk::ImageAspectFlags::COLOR),
            ],
        );
        for image in [luma.image, chroma.image] {
            barrier(
                device,
                command,
                image,
                (TRANSFER_SRC, vk::ImageLayout::GENERAL),
                (family, vk::QUEUE_FAMILY_FOREIGN_EXT),
            );
        }
    })?;
    renderer.send(None)?;
    renderer.finish()
}

fn copy_planes(
    device: &Device,
    command: vk::CommandBuffer,
    textures: Textures,
    sources: [(vk::Image, vk::ImageAspectFlags); 2],
) {
    let targets = [
        (textures.luma, textures.video),
        (textures.chroma, textures.chroma_size),
    ];
    for ((source, aspect), (target, extent)) in sources.into_iter().zip(targets) {
        transition(device, command, target, SHADER_READ, TRANSFER_DST);
        let region = vk::ImageCopy::builder()
            .src_subresource(layers(aspect))
            .dst_subresource(layers(vk::ImageAspectFlags::COLOR))
            .extent(vk::Extent3D {
                width: extent.w,
                height: extent.h,
                depth: 1,
            });
        unsafe {
            device.cmd_copy_image(command, source, TRANSFER_SRC, target, TRANSFER_DST, &[region]);
        }
        transition(device, command, target, TRANSFER_DST, SHADER_READ);
    }
}

fn layers(aspect: vk::ImageAspectFlags) -> vk::ImageSubresourceLayersBuilder {
    vk::ImageSubresourceLayers::builder()
        .aspect_mask(aspect)
        .mip_level(0)
        .base_array_layer(0)
        .layer_count(1)
}

fn barrier(
    device: &Device,
    command: vk::CommandBuffer,
    image: vk::Image,
    (from, to): (vk::ImageLayout, vk::ImageLayout),
    (source_family, destination_family): (u32, u32),
) {
    let reading = to == TRANSFER_SRC;
    let range = vk::ImageSubresourceRange::builder()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(0)
        .level_count(1)
        .base_array_layer(0)
        .layer_count(1);
    let barrier = vk::ImageMemoryBarrier::builder()
        .old_layout(from)
        .new_layout(to)
        .src_queue_family_index(source_family)
        .dst_queue_family_index(destination_family)
        .image(image)
        .subresource_range(range)
        .src_access_mask(if reading {
            vk::AccessFlags::empty()
        } else {
            vk::AccessFlags::TRANSFER_READ
        })
        .dst_access_mask(if reading {
            vk::AccessFlags::TRANSFER_READ
        } else {
            vk::AccessFlags::empty()
        });
    let (source_stage, destination_stage) = if reading {
        (
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::PipelineStageFlags::TRANSFER,
        )
    } else {
        (
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::BOTTOM_OF_PIPE,
        )
    };
    unsafe {
        device.cmd_pipeline_barrier(
            command,
            source_stage,
            destination_stage,
            vk::DependencyFlags::empty(),
            &[] as &[vk::MemoryBarrier],
            &[] as &[vk::BufferMemoryBarrier],
            &[barrier],
        );
    }
}

struct Imported<'a> {
    gpu: &'a Gpu,
    image: vk::Image,
    memory: vk::DeviceMemory,
}

impl<'a> Imported<'a> {
    fn layer(
        gpu: &'a Gpu,
        descriptor: &ff::AVDRMFrameDescriptor,
        index: usize,
        (fourcc, format): (u32, vk::Format),
        size: Size,
    ) -> Result<Self, LinuxError> {
        let unusable = || LinuxError::Unavailable("this VA-API surface layout");
        let layer = &descriptor.layers[index];
        let count = usize::try_from(layer.nb_planes).map_err(|_| unusable())?;
        let planes = layer
            .planes
            .get(..count)
            .filter(|planes| !planes.is_empty())
            .ok_or_else(unusable)?;
        let object_index = planes[0].object_index;
        if layer.format != fourcc || planes.iter().any(|plane| plane.object_index != object_index) {
            return Err(unusable());
        }
        let object = usize::try_from(object_index)
            .ok()
            .and_then(|object_index| descriptor.objects.get(object_index))
            .filter(|object| object.format_modifier != DRM_FORMAT_MOD_INVALID)
            .ok_or_else(unusable)?;
        let layouts = planes
            .iter()
            .map(|plane| {
                Some(vk::SubresourceLayout {
                    offset: u64::try_from(plane.offset).ok()?,
                    size: 0,
                    row_pitch: u64::try_from(plane.pitch).ok()?,
                    array_pitch: 0,
                    depth_pitch: 0,
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(unusable)?;
        let mut imported = Self {
            gpu,
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
        };
        imported.image = create_image(gpu, format, size, object.format_modifier, &layouts)?;
        imported.memory = import_memory(gpu, imported.image, object.fd)?;
        unsafe { gpu.device.bind_image_memory(imported.image, imported.memory, 0) }.map_err(gpu_error)?;
        Ok(imported)
    }
}

impl Drop for Imported<'_> {
    fn drop(&mut self) {
        unsafe {
            self.gpu.device.destroy_image(self.image, None);
            self.gpu.device.free_memory(self.memory, None);
        }
    }
}

fn create_image(
    gpu: &Gpu,
    format: vk::Format,
    size: Size,
    modifier: u64,
    layouts: &[vk::SubresourceLayout],
) -> Result<vk::Image, LinuxError> {
    let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::builder()
        .drm_format_modifier(modifier)
        .plane_layouts(layouts);
    let mut external = vk::ExternalMemoryImageCreateInfo::builder()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let info = vk::ImageCreateInfo::builder()
        .image_type(vk::ImageType::_2D)
        .format(format)
        .extent(vk::Extent3D {
            width: size.w,
            height: size.h,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::TRANSFER_SRC)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::PREINITIALIZED)
        .push_next(&mut external)
        .push_next(&mut explicit);
    unsafe { gpu.device.create_image(&info, None) }.map_err(gpu_error)
}

fn import_memory(gpu: &Gpu, image: vk::Image, fd: i32) -> Result<vk::DeviceMemory, LinuxError> {
    let exported = unsafe { BorrowedFd::borrow_raw(fd) };
    let owned = rustix::io::fcntl_dupfd_cloexec(exported, 0)
        .map_err(|error| LinuxError::failed("duplicating a VA-API surface", error))?;
    let device = &gpu.device;
    let mut properties = vk::MemoryFdPropertiesKHR::default();
    unsafe {
        device.get_memory_fd_properties_khr(
            vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
            owned.as_raw_fd(),
            &mut properties,
        )
    }
    .map_err(gpu_error)?;
    let requirements = unsafe { device.get_image_memory_requirements(image) };
    let index = memory_type_index(
        &gpu.memory,
        requirements.memory_type_bits & properties.memory_type_bits,
        vk::MemoryPropertyFlags::empty(),
    )
    .ok_or(LinuxError::Unavailable("memory to import a VA-API surface"))?;
    let mut import = vk::ImportMemoryFdInfoKHR::builder()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
        .fd(owned.as_raw_fd());
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::builder().image(image);
    let info = vk::MemoryAllocateInfo::builder()
        .allocation_size(requirements.size)
        .memory_type_index(index)
        .push_next(&mut import)
        .push_next(&mut dedicated);
    let memory = unsafe { device.allocate_memory(&info, None) }.map_err(gpu_error)?;
    mem::forget(owned);
    Ok(memory)
}
