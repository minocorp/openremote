#![allow(unsafe_code)]

use std::{
    os::fd::{FromRawFd, OwnedFd},
    sync::Arc,
};

use openremote_media::{Rect, Size};
use vulkanalia::{
    Device,
    prelude::v1_3::*,
    vk::{
        self, ExtImageDrmFormatModifierExtensionDeviceCommands, KhrExternalMemoryFdExtensionDeviceCommands,
    },
};

use super::{
    color,
    decode::{self, Decoded},
    gpu::{Gpu, HostBuffer, TARGET_FORMAT, Texture, Timeline, color_range, color_view, gpu_error},
    layout,
    planes::{self, Picture},
};
use crate::error::LinuxError;

const UNIFORM_BYTES: usize = 64;

#[derive(Debug)]
pub(crate) struct Export {
    pub(crate) fd: OwnedFd,
    pub(crate) modifier: u64,
    pub(crate) offset: u32,
    pub(crate) stride: u32,
}

pub(crate) struct Target {
    gpu: Arc<Gpu>,
    image: vk::Image,
    view: vk::ImageView,
    memory: vk::DeviceMemory,
    size: Size,
    final_layout: vk::ImageLayout,
    export: Option<Export>,
}

impl Target {
    pub(crate) fn offscreen(gpu: &Arc<Gpu>, size: Size) -> Result<Self, LinuxError> {
        let info = target_info(size)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC);
        let mut target = Self::empty(gpu, size, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
        target.image = unsafe { gpu.device.create_image(&info, None) }.map_err(gpu_error)?;
        target.attach_memory(None)?;
        Ok(target)
    }

    pub(crate) fn exported(gpu: &Arc<Gpu>, size: Size, modifiers: &[u64]) -> Result<Self, LinuxError> {
        let mut external = vk::ExternalMemoryImageCreateInfo::builder()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut listed =
            vk::ImageDrmFormatModifierListCreateInfoEXT::builder().drm_format_modifiers(modifiers);
        let info = target_info(size)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .push_next(&mut external)
            .push_next(&mut listed);
        let mut target = Self::empty(gpu, size, vk::ImageLayout::GENERAL);
        target.image = unsafe { gpu.device.create_image(&info, None) }.map_err(gpu_error)?;
        target.attach_memory(Some(target.image))?;
        target.export = Some(target.export_plane0()?);
        Ok(target)
    }

    pub(crate) const fn size(&self) -> Size {
        self.size
    }

    pub(crate) const fn export(&self) -> Option<&Export> {
        self.export.as_ref()
    }

    fn empty(gpu: &Arc<Gpu>, size: Size, final_layout: vk::ImageLayout) -> Self {
        Self {
            gpu: Arc::clone(gpu),
            image: vk::Image::null(),
            view: vk::ImageView::null(),
            memory: vk::DeviceMemory::null(),
            size,
            final_layout,
            export: None,
        }
    }

    fn attach_memory(&mut self, export: Option<vk::Image>) -> Result<(), LinuxError> {
        let device = &self.gpu.device;
        let requirements = unsafe { device.get_image_memory_requirements(self.image) };
        self.memory = self
            .gpu
            .allocate(requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL, export)?;
        unsafe { device.bind_image_memory(self.image, self.memory, 0) }.map_err(gpu_error)?;
        self.view = color_view(&self.gpu, self.image, TARGET_FORMAT)?;
        Ok(())
    }

    fn export_plane0(&self) -> Result<Export, LinuxError> {
        let device = &self.gpu.device;
        let mut properties = vk::ImageDrmFormatModifierPropertiesEXT::default();
        let plane = vk::ImageSubresource::builder()
            .aspect_mask(vk::ImageAspectFlags::MEMORY_PLANE_0_EXT)
            .mip_level(0)
            .array_layer(0);
        let info = vk::MemoryGetFdInfoKHR::builder()
            .memory(self.memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let (layout, raw) = unsafe {
            device
                .get_image_drm_format_modifier_properties_ext(self.image, &mut properties)
                .map_err(gpu_error)?;
            (
                device.get_image_subresource_layout(self.image, &plane),
                device.get_memory_fd_khr(&info).map_err(gpu_error)?,
            )
        };
        Ok(Export {
            fd: unsafe { OwnedFd::from_raw_fd(raw) },
            modifier: properties.drm_format_modifier,
            offset: u32::try_from(layout.offset).map_err(|_| gpu_error("plane offset"))?,
            stride: u32::try_from(layout.row_pitch).map_err(|_| gpu_error("plane stride"))?,
        })
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        unsafe {
            self.gpu.device.destroy_image_view(self.view, None);
            self.gpu.device.destroy_image(self.image, None);
            self.gpu.device.free_memory(self.memory, None);
        }
    }
}

fn target_info<'a>(size: Size) -> vk::ImageCreateInfoBuilder<'a> {
    vk::ImageCreateInfo::builder()
        .image_type(vk::ImageType::_2D)
        .format(TARGET_FORMAT)
        .extent(vk::Extent3D {
            width: size.w.max(1),
            height: size.h.max(1),
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Textures {
    pub(super) luma: vk::Image,
    pub(super) chroma: vk::Image,
    pub(super) video: Size,
    pub(super) chroma_size: Size,
}

pub(crate) struct Renderer {
    gpu: Arc<Gpu>,
    video: Size,
    chroma: Size,
    bit_depth: u8,
    luma: Texture,
    chroma_texture: Texture,
    overlay: Texture,
    uniforms: HostBuffer,
    staging: HostBuffer,
    readback: Option<HostBuffer>,
    pool: vk::CommandPool,
    command: vk::CommandBuffer,
    fence: vk::Fence,
    descriptors: vk::DescriptorPool,
    set: vk::DescriptorSet,
}

impl Renderer {
    pub(crate) fn new(gpu: &Arc<Gpu>, video: Size, chroma: Size, bit_depth: u8) -> Result<Self, LinuxError> {
        let (luma_format, chroma_format) = if bit_depth > 8 {
            (vk::Format::R16_UNORM, vk::Format::R16G16_UNORM)
        } else {
            (vk::Format::R8_UNORM, vk::Format::R8G8_UNORM)
        };
        let sample = planes::sample_bytes(bit_depth);
        let picture_bytes = byte_count(video.area()) * sample + byte_count(chroma.area()) * sample * 2;
        let staging_bytes = picture_bytes.max(byte_count(video.area()) * 4);
        let mut renderer = Self {
            gpu: Arc::clone(gpu),
            video,
            chroma,
            bit_depth,
            luma: Texture::sampled(gpu, video, luma_format)?,
            chroma_texture: Texture::sampled(gpu, chroma, chroma_format)?,
            overlay: Texture::sampled(gpu, video, vk::Format::R8G8B8A8_UNORM)?,
            uniforms: HostBuffer::new(gpu, UNIFORM_BYTES, vk::BufferUsageFlags::UNIFORM_BUFFER)?,
            staging: HostBuffer::new(gpu, staging_bytes, vk::BufferUsageFlags::TRANSFER_SRC)?,
            readback: None,
            pool: vk::CommandPool::null(),
            command: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            descriptors: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
        };
        renderer.prepare()?;
        Ok(renderer)
    }

    pub(crate) const fn video(&self) -> Size {
        self.video
    }

    pub(crate) fn upload_overlay(&mut self, rect: Rect, rgba: &[u8]) -> Result<(), LinuxError> {
        if rgba.len() != rect.w as usize * rect.h as usize * 4 || rgba.len() > self.staging.capacity() {
            return Err(gpu_error("overlay tile does not fit"));
        }
        self.staging.write(0, rgba);
        let image = self.overlay.image;
        let buffer = self.staging.buffer;
        self.run(|device, command| {
            transition(device, command, image, SHADER_READ, TRANSFER_DST);
            copy_to_image(device, command, buffer, image, 0, rect);
            transition(device, command, image, TRANSFER_DST, SHADER_READ);
        })
    }

    pub(crate) fn clear_overlay(&mut self, rect: Rect) -> Result<(), LinuxError> {
        let zeros = vec![0u8; rect.w as usize * rect.h as usize * 4];
        self.upload_overlay(rect, &zeros)
    }

    pub(crate) fn upload(&mut self, decoded: &Decoded) -> Result<(), LinuxError> {
        match decoded {
            Decoded::Memory(picture) => self.upload_picture(picture),
            Decoded::Device(frame) => {
                if frame.size != self.video || !frame.plan.fits(self.video, self.chroma, self.bit_depth) {
                    return Err(gpu_error("decoded frame does not match the configured stream"));
                }
                decode::copy(self, frame)
            }
        }
    }

    pub(crate) fn upload_picture(&mut self, picture: &Picture) -> Result<(), LinuxError> {
        if picture.size != self.video
            || picture.chroma_size != self.chroma
            || picture.bit_depth != self.bit_depth
        {
            return Err(gpu_error("picture does not match the configured stream"));
        }
        self.staging.write(0, &picture.luma);
        self.staging.write(picture.luma.len(), &picture.chroma);
        let planes = [
            (self.luma.image, 0, Rect::new(0, 0, self.video.w, self.video.h)),
            (
                self.chroma_texture.image,
                picture.luma.len(),
                Rect::new(0, 0, self.chroma.w, self.chroma.h),
            ),
        ];
        let buffer = self.staging.buffer;
        self.run(|device, command| {
            for (image, offset, rect) in planes {
                transition(device, command, image, SHADER_READ, TRANSFER_DST);
                copy_to_image(device, command, buffer, image, offset as u64, rect);
                transition(device, command, image, TRANSFER_DST, SHADER_READ);
            }
        })
    }

    pub(crate) fn draw(&mut self, target: &Target) -> Result<(), LinuxError> {
        if target.size.area() == 0 {
            return Ok(());
        }
        let viewport = layout::fit(self.video, target.size);
        self.uniforms
            .write(0, &color::uniforms(self.bit_depth, self.video, viewport));
        let pipeline = (self.gpu.pipeline, self.gpu.pipeline_layout, self.set);
        self.run(|device, command| {
            transition(
                device,
                command,
                target.image,
                vk::ImageLayout::UNDEFINED,
                COLOR_ATTACHMENT,
            );
            render_pass(device, command, target, viewport, pipeline);
            transition(
                device,
                command,
                target.image,
                COLOR_ATTACHMENT,
                target.final_layout,
            );
        })
    }

    pub(super) const fn textures(&self) -> Textures {
        Textures {
            luma: self.luma.image,
            chroma: self.chroma_texture.image,
            video: self.video,
            chroma_size: self.chroma,
        }
    }

    pub(super) const fn gpu(&self) -> &Arc<Gpu> {
        &self.gpu
    }

    pub(crate) fn read_back(&mut self, target: &Target) -> Result<Vec<u8>, LinuxError> {
        let bytes = byte_count(target.size.area()) * 4;
        if self
            .readback
            .as_ref()
            .is_none_or(|buffer| buffer.capacity() < bytes)
        {
            self.readback = Some(HostBuffer::new(
                &self.gpu,
                bytes,
                vk::BufferUsageFlags::TRANSFER_DST,
            )?);
        }
        let Some(readback) = &self.readback else {
            return Err(gpu_error("readback buffer"));
        };
        let destination = readback.buffer;
        let size = target.size;
        self.run(|device, command| {
            let region = vk::BufferImageCopy::builder()
                .image_subresource(color_layers())
                .image_extent(vk::Extent3D {
                    width: size.w,
                    height: size.h,
                    depth: 1,
                });
            unsafe {
                device.cmd_copy_image_to_buffer(
                    command,
                    target.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    destination,
                    &[region],
                );
            }
        })?;
        Ok(self
            .readback
            .as_ref()
            .map_or_else(Vec::new, |buffer| buffer.read(bytes)))
    }

    fn prepare(&mut self) -> Result<(), LinuxError> {
        let device = &self.gpu.device;
        let pool_info = vk::CommandPoolCreateInfo::builder()
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
            .queue_family_index(self.gpu.family);
        self.pool = unsafe { device.create_command_pool(&pool_info, None) }.map_err(gpu_error)?;
        let allocate = vk::CommandBufferAllocateInfo::builder()
            .command_pool(self.pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        self.command = unsafe { device.allocate_command_buffers(&allocate) }.map_err(gpu_error)?[0];
        self.fence =
            unsafe { device.create_fence(&vk::FenceCreateInfo::builder(), None) }.map_err(gpu_error)?;
        let sizes = [
            vk::DescriptorPoolSize::builder()
                .type_(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(3),
            vk::DescriptorPoolSize::builder()
                .type_(vk::DescriptorType::SAMPLER)
                .descriptor_count(1),
            vk::DescriptorPoolSize::builder()
                .type_(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(1),
        ];
        let descriptor_pool = vk::DescriptorPoolCreateInfo::builder()
            .max_sets(1)
            .pool_sizes(&sizes);
        self.descriptors =
            unsafe { device.create_descriptor_pool(&descriptor_pool, None) }.map_err(gpu_error)?;
        let layouts = [self.gpu.set_layout];
        let set_info = vk::DescriptorSetAllocateInfo::builder()
            .descriptor_pool(self.descriptors)
            .set_layouts(&layouts);
        self.set = unsafe { device.allocate_descriptor_sets(&set_info) }.map_err(gpu_error)?[0];
        self.write_descriptors();
        self.run_initial_layouts()
    }

    fn write_descriptors(&self) {
        let image = |view| {
            [vk::DescriptorImageInfo::builder()
                .image_view(view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)]
        };
        let luma = image(self.luma.view);
        let chroma = image(self.chroma_texture.view);
        let overlay = image(self.overlay.view);
        let sampler = [vk::DescriptorImageInfo::builder().sampler(self.gpu.sampler)];
        let uniforms = [vk::DescriptorBufferInfo::builder()
            .buffer(self.uniforms.buffer)
            .offset(0)
            .range(UNIFORM_BYTES as u64)];
        let write = |binding, kind| {
            vk::WriteDescriptorSet::builder()
                .dst_set(self.set)
                .dst_binding(binding)
                .descriptor_type(kind)
        };
        let writes = [
            write(0, vk::DescriptorType::SAMPLED_IMAGE).image_info(&luma),
            write(1, vk::DescriptorType::SAMPLED_IMAGE).image_info(&chroma),
            write(2, vk::DescriptorType::SAMPLED_IMAGE).image_info(&overlay),
            write(3, vk::DescriptorType::SAMPLER).image_info(&sampler),
            write(4, vk::DescriptorType::UNIFORM_BUFFER).buffer_info(&uniforms),
        ];
        unsafe {
            self.gpu
                .device
                .update_descriptor_sets(&writes, &[] as &[vk::CopyDescriptorSet]);
        }
    }

    fn run_initial_layouts(&mut self) -> Result<(), LinuxError> {
        let images = [self.luma.image, self.chroma_texture.image, self.overlay.image];
        let overlay = self.overlay.image;
        self.run(|device, command| {
            for image in images {
                transition(device, command, image, vk::ImageLayout::UNDEFINED, TRANSFER_DST);
            }
            let clear = vk::ClearColorValue { float32: [0.0; 4] };
            unsafe {
                device.cmd_clear_color_image(command, overlay, TRANSFER_DST, &clear, &[color_range()]);
            }
            for image in images {
                transition(device, command, image, TRANSFER_DST, SHADER_READ);
            }
        })
    }

    fn run(&self, record: impl FnOnce(&Device, vk::CommandBuffer)) -> Result<(), LinuxError> {
        self.record(record)?;
        self.gpu.submit(self.command, self.fence)
    }

    pub(super) fn record(&self, record: impl FnOnce(&Device, vk::CommandBuffer)) -> Result<(), LinuxError> {
        let device = &self.gpu.device;
        let begin = vk::CommandBufferBeginInfo::builder().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        unsafe { device.begin_command_buffer(self.command, &begin) }.map_err(gpu_error)?;
        record(device, self.command);
        unsafe { device.end_command_buffer(self.command) }.map_err(gpu_error)
    }

    pub(super) fn send(&self, timeline: Option<Timeline>) -> Result<(), LinuxError> {
        self.gpu.send(self.command, self.fence, timeline)
    }

    pub(super) fn finish(&self) -> Result<(), LinuxError> {
        self.gpu.finish(self.fence)
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            let device = &self.gpu.device;
            device.destroy_descriptor_pool(self.descriptors, None);
            device.destroy_fence(self.fence, None);
            device.destroy_command_pool(self.pool, None);
        }
    }
}

pub(super) const SHADER_READ: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
pub(super) const TRANSFER_DST: vk::ImageLayout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
const COLOR_ATTACHMENT: vk::ImageLayout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;

fn stage_and_access(layout: vk::ImageLayout) -> (vk::PipelineStageFlags, vk::AccessFlags) {
    match layout {
        vk::ImageLayout::TRANSFER_DST_OPTIMAL => {
            (vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_WRITE)
        }
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL => {
            (vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_READ)
        }
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL => (
            vk::PipelineStageFlags::FRAGMENT_SHADER,
            vk::AccessFlags::SHADER_READ,
        ),
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL => (
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
        ),
        vk::ImageLayout::GENERAL => (
            vk::PipelineStageFlags::ALL_COMMANDS,
            vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE,
        ),
        _ => (vk::PipelineStageFlags::TOP_OF_PIPE, vk::AccessFlags::empty()),
    }
}

pub(super) fn transition(
    device: &Device,
    command: vk::CommandBuffer,
    image: vk::Image,
    from: vk::ImageLayout,
    to: vk::ImageLayout,
) {
    let (source_stage, source_access) = stage_and_access(from);
    let (destination_stage, destination_access) = stage_and_access(to);
    let barrier = vk::ImageMemoryBarrier::builder()
        .old_layout(from)
        .new_layout(to)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(color_range())
        .src_access_mask(source_access)
        .dst_access_mask(destination_access);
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

fn color_layers() -> vk::ImageSubresourceLayersBuilder {
    vk::ImageSubresourceLayers::builder()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .mip_level(0)
        .base_array_layer(0)
        .layer_count(1)
}

fn copy_to_image(
    device: &Device,
    command: vk::CommandBuffer,
    buffer: vk::Buffer,
    image: vk::Image,
    offset: u64,
    rect: Rect,
) {
    let region = vk::BufferImageCopy::builder()
        .buffer_offset(offset)
        .image_subresource(color_layers())
        .image_offset(vk::Offset3D {
            x: i32::try_from(rect.x).unwrap_or(i32::MAX),
            y: i32::try_from(rect.y).unwrap_or(i32::MAX),
            z: 0,
        })
        .image_extent(vk::Extent3D {
            width: rect.w,
            height: rect.h,
            depth: 1,
        });
    unsafe { device.cmd_copy_buffer_to_image(command, buffer, image, TRANSFER_DST, &[region]) };
}

fn render_pass(
    device: &Device,
    command: vk::CommandBuffer,
    target: &Target,
    viewport: Rect,
    (pipeline, pipeline_layout, set): (vk::Pipeline, vk::PipelineLayout, vk::DescriptorSet),
) {
    let black = vk::ClearValue {
        color: vk::ClearColorValue {
            float32: [0.0, 0.0, 0.0, 1.0],
        },
    };
    let attachments = [vk::RenderingAttachmentInfo::builder()
        .image_view(target.view)
        .image_layout(COLOR_ATTACHMENT)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .clear_value(black)];
    let whole = vk::Rect2D {
        offset: vk::Offset2D { x: 0, y: 0 },
        extent: vk::Extent2D {
            width: target.size.w,
            height: target.size.h,
        },
    };
    let rendering = vk::RenderingInfo::builder()
        .render_area(whole)
        .layer_count(1)
        .color_attachments(&attachments);
    let area = vk::Rect2D {
        offset: vk::Offset2D {
            x: i32::try_from(viewport.x).unwrap_or(0),
            y: i32::try_from(viewport.y).unwrap_or(0),
        },
        extent: vk::Extent2D {
            width: viewport.w,
            height: viewport.h,
        },
    };
    let placed = vk::Viewport {
        x: float(viewport.x),
        y: float(viewport.y),
        width: float(viewport.w),
        height: float(viewport.h),
        min_depth: 0.0,
        max_depth: 1.0,
    };
    unsafe {
        device.cmd_begin_rendering(command, &rendering);
        device.cmd_bind_pipeline(command, vk::PipelineBindPoint::GRAPHICS, pipeline);
        device.cmd_set_viewport(command, 0, &[placed]);
        device.cmd_set_scissor(command, 0, &[area]);
        device.cmd_bind_descriptor_sets(
            command,
            vk::PipelineBindPoint::GRAPHICS,
            pipeline_layout,
            0,
            &[set],
            &[],
        );
        device.cmd_draw(command, 3, 1, 0, 0);
        device.cmd_end_rendering(command);
    }
}

fn byte_count(area: u64) -> usize {
    usize::try_from(area).unwrap_or(usize::MAX)
}

fn float(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}
