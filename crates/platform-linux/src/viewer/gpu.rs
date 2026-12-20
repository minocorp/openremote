#![allow(unsafe_code)]

use std::{
    ffi::{CStr, c_char},
    fmt::Display,
    ptr, slice,
    sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, Weak},
};

use openremote_media::Size;
use vulkanalia::{
    Device, Entry, Instance,
    loader::{LIBRARY, LibloadingLoader},
    prelude::v1_3::*,
    vk,
};

use super::decode::EngineCap;
use crate::error::LinuxError;

const SHADER: &[u8] = include_bytes!("../../generated/present.spv");
const VERTEX_ENTRY: &[u8] = b"present_vertex\0";
const FRAGMENT_ENTRY: &[u8] = b"present_fragment\0";
pub(super) const TARGET_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DMABUF_EXTENSIONS: [vk::ExtensionName; 3] = [
    vk::KHR_EXTERNAL_MEMORY_FD_EXTENSION.name,
    vk::EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION.name,
    vk::EXT_IMAGE_DRM_FORMAT_MODIFIER_EXTENSION.name,
];
const VIDEO_EXTENSIONS: [vk::ExtensionName; 2] = [
    vk::KHR_VIDEO_QUEUE_EXTENSION.name,
    vk::KHR_VIDEO_DECODE_QUEUE_EXTENSION.name,
];
const CODEC_EXTENSIONS: [vk::ExtensionName; 2] = [
    vk::KHR_VIDEO_DECODE_H264_EXTENSION.name,
    vk::KHR_VIDEO_DECODE_H265_EXTENSION.name,
];

static SHARED: Mutex<Weak<Gpu>> = Mutex::new(Weak::new());

pub(super) fn gpu_error(error: impl Display) -> LinuxError {
    LinuxError::failed("Vulkan", error)
}

pub(crate) struct Gpu {
    _entry: Entry,
    pub(super) instance: Instance,
    pub(super) physical: vk::PhysicalDevice,
    pub(super) device: Device,
    pub(super) queue: vk::Queue,
    pub(super) family: u32,
    pub(super) video_family: Option<u32>,
    pub(super) extensions: Vec<vk::ExtensionName>,
    pub(super) render_node: Option<u32>,
    pub(super) imports_foreign: bool,
    pub(super) queue_lock: QueueLock,
    pub(super) hardware: OnceLock<Vec<EngineCap>>,
    pub(super) memory: vk::PhysicalDeviceMemoryProperties,
    pub(super) set_layout: vk::DescriptorSetLayout,
    pub(super) pipeline_layout: vk::PipelineLayout,
    pub(super) pipeline: vk::Pipeline,
    pub(super) sampler: vk::Sampler,
    modifiers: Vec<u64>,
    name: String,
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Gpu")
            .field("name", &self.name)
            .field("modifiers", &self.modifiers.len())
            .field("video_family", &self.video_family)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub(crate) struct QueueLock {
    busy: Mutex<bool>,
    freed: Condvar,
}

impl QueueLock {
    pub(crate) fn acquire(&self) {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        while *busy {
            busy = self.freed.wait(busy).unwrap_or_else(PoisonError::into_inner);
        }
        *busy = true;
    }

    pub(crate) fn release(&self) {
        *self.busy.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.freed.notify_one();
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Timeline {
    pub(super) semaphore: vk::Semaphore,
    pub(super) wait: u64,
    pub(super) signal: u64,
}

struct Candidate {
    physical: vk::PhysicalDevice,
    family: u32,
    exports_dmabuf: bool,
    imports_foreign: bool,
    video: Option<(u32, Vec<vk::ExtensionName>)>,
    render_node: Option<u32>,
    rank: u32,
    name: String,
}

impl Candidate {
    fn extensions(&self, video: bool) -> Vec<vk::ExtensionName> {
        let mut names = Vec::new();
        if self.exports_dmabuf {
            names.extend(DMABUF_EXTENSIONS);
        }
        if self.imports_foreign {
            names.push(vk::EXT_QUEUE_FAMILY_FOREIGN_EXTENSION.name);
        }
        if video && let Some((_, extensions)) = &self.video {
            names.extend(extensions.iter().copied());
        }
        names
    }
}

pub(super) fn video_family(families: &[vk::QueueFamilyProperties], graphics: usize) -> Option<u32> {
    let needed = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE;
    if !families.get(graphics)?.queue_flags.contains(needed) {
        return None;
    }
    let decode = families
        .iter()
        .position(|family| family.queue_flags.contains(vk::QueueFlags::VIDEO_DECODE_KHR))?;
    u32::try_from(decode).ok()
}

pub(super) fn preference(device_type: vk::PhysicalDeviceType, exports_dmabuf: bool) -> u32 {
    let kind = match device_type {
        vk::PhysicalDeviceType::DISCRETE_GPU => 4,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 3,
        vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
        vk::PhysicalDeviceType::CPU => 1,
        _ => 0,
    };
    kind * 2 + u32::from(exports_dmabuf)
}

pub(super) fn memory_type_index(
    properties: &vk::PhysicalDeviceMemoryProperties,
    allowed: u32,
    wanted: vk::MemoryPropertyFlags,
) -> Option<u32> {
    (0..properties.memory_type_count).find(|&index| {
        allowed & (1 << index) != 0
            && properties.memory_types[index as usize]
                .property_flags
                .contains(wanted)
    })
}

impl Gpu {
    pub(crate) fn new() -> Result<Arc<Self>, LinuxError> {
        let loader =
            unsafe { LibloadingLoader::new(LIBRARY) }.map_err(|_| LinuxError::Unavailable("Vulkan"))?;
        let entry = unsafe { Entry::new(loader) }.map_err(|_| LinuxError::Unavailable("Vulkan"))?;
        let application = vk::ApplicationInfo::builder()
            .application_name(b"openremote\0")
            .api_version(vk::make_version(1, 3, 0));
        let instance_info = vk::InstanceCreateInfo::builder().application_info(&application);
        let instance = unsafe { entry.create_instance(&instance_info, None) }.map_err(gpu_error)?;
        match Self::on_best_device(&instance) {
            Ok(selected) => Self::open(entry, instance, selected),
            Err(error) => {
                unsafe { instance.destroy_instance(None) };
                Err(error)
            }
        }
    }

    pub(crate) fn shared() -> Result<Arc<Self>, LinuxError> {
        let mut slot = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(gpu) = slot.upgrade() {
            return Ok(gpu);
        }
        let gpu = Self::new()?;
        *slot = Arc::downgrade(&gpu);
        Ok(gpu)
    }

    pub(crate) fn existing() -> Option<Arc<Self>> {
        SHARED.lock().unwrap_or_else(PoisonError::into_inner).upgrade()
    }

    pub(crate) fn modifiers(&self) -> &[u64] {
        &self.modifiers
    }

    pub(super) fn submit(&self, command: vk::CommandBuffer, fence: vk::Fence) -> Result<(), LinuxError> {
        self.send(command, fence, None)?;
        self.finish(fence)
    }

    pub(super) fn send(
        &self,
        command: vk::CommandBuffer,
        fence: vk::Fence,
        timeline: Option<Timeline>,
    ) -> Result<(), LinuxError> {
        let commands = [command];
        let semaphores = [timeline.map_or(vk::Semaphore::null(), |timeline| timeline.semaphore)];
        let waits = [timeline.map_or(0, |timeline| timeline.wait)];
        let signals = [timeline.map_or(0, |timeline| timeline.signal)];
        let stages = [vk::PipelineStageFlags::TRANSFER];
        let mut values = vk::TimelineSemaphoreSubmitInfo::builder()
            .wait_semaphore_values(&waits)
            .signal_semaphore_values(&signals);
        let plain = vk::SubmitInfo::builder().command_buffers(&commands);
        let submit = if timeline.is_some() {
            plain
                .wait_semaphores(&semaphores)
                .wait_dst_stage_mask(&stages)
                .signal_semaphores(&semaphores)
                .push_next(&mut values)
        } else {
            plain
        };
        self.queue_lock.acquire();
        let sent = unsafe { self.device.queue_submit(self.queue, &[submit], fence) };
        self.queue_lock.release();
        sent.map_err(gpu_error)
    }

    pub(super) fn finish(&self, fence: vk::Fence) -> Result<(), LinuxError> {
        unsafe {
            self.device
                .wait_for_fences(&[fence], true, u64::MAX)
                .map_err(gpu_error)?;
            self.device.reset_fences(&[fence]).map_err(gpu_error)
        }
    }

    pub(super) fn allocate(
        &self,
        requirements: vk::MemoryRequirements,
        wanted: vk::MemoryPropertyFlags,
        export: Option<vk::Image>,
    ) -> Result<vk::DeviceMemory, LinuxError> {
        let index = memory_type_index(&self.memory, requirements.memory_type_bits, wanted)
            .or_else(|| {
                memory_type_index(
                    &self.memory,
                    requirements.memory_type_bits,
                    vk::MemoryPropertyFlags::empty(),
                )
            })
            .ok_or(LinuxError::Unavailable("a suitable memory type"))?;
        let info = vk::MemoryAllocateInfo::builder()
            .allocation_size(requirements.size)
            .memory_type_index(index);
        let memory = match export {
            None => unsafe { self.device.allocate_memory(&info, None) },
            Some(image) => {
                let mut exported = vk::ExportMemoryAllocateInfo::builder()
                    .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::builder().image(image);
                let info = info.push_next(&mut exported).push_next(&mut dedicated);
                unsafe { self.device.allocate_memory(&info, None) }
            }
        };
        memory.map_err(gpu_error)
    }

    fn on_best_device(instance: &Instance) -> Result<Candidate, LinuxError> {
        let devices = unsafe { instance.enumerate_physical_devices() }.map_err(gpu_error)?;
        devices
            .into_iter()
            .filter_map(|physical| Self::candidate(instance, physical))
            .max_by_key(|candidate| candidate.rank)
            .ok_or(LinuxError::Unavailable(
                "a Vulkan 1.3 device with dynamic rendering",
            ))
    }

    fn candidate(instance: &Instance, physical: vk::PhysicalDevice) -> Option<Candidate> {
        let properties = unsafe { instance.get_physical_device_properties(physical) };
        if properties.api_version < vk::make_version(1, 3, 0) {
            return None;
        }
        let mut features11 = vk::PhysicalDeviceVulkan11Features::builder();
        let mut features12 = vk::PhysicalDeviceVulkan12Features::builder();
        let mut features13 = vk::PhysicalDeviceVulkan13Features::builder();
        let mut features = vk::PhysicalDeviceFeatures2::builder()
            .push_next(&mut features11)
            .push_next(&mut features12)
            .push_next(&mut features13);
        unsafe { instance.get_physical_device_features2(physical, &mut features) };
        if features13.dynamic_rendering == vk::FALSE {
            return None;
        }
        let families = unsafe { instance.get_physical_device_queue_family_properties(physical) };
        let family = families
            .iter()
            .position(|family| family.queue_flags.contains(vk::QueueFlags::GRAPHICS))?;
        let available = unsafe { instance.enumerate_device_extension_properties(physical, None) }.ok()?;
        let has = |wanted: &vk::ExtensionName| {
            available
                .iter()
                .any(|extension| extension.extension_name == *wanted)
        };
        let exports_dmabuf = DMABUF_EXTENSIONS.iter().all(has);
        let video_features = features11.sampler_ycbcr_conversion == vk::TRUE
            && features12.timeline_semaphore == vk::TRUE
            && features12.host_query_reset == vk::TRUE
            && features13.synchronization2 == vk::TRUE;
        let codecs: Vec<vk::ExtensionName> = CODEC_EXTENSIONS.into_iter().filter(|name| has(name)).collect();
        let video = (video_features && VIDEO_EXTENSIONS.iter().all(has) && !codecs.is_empty())
            .then(|| video_family(&families, family))
            .flatten()
            .map(|decode| (decode, VIDEO_EXTENSIONS.into_iter().chain(codecs).collect()));
        Some(Candidate {
            physical,
            family: u32::try_from(family).ok()?,
            exports_dmabuf,
            imports_foreign: exports_dmabuf && has(&vk::EXT_QUEUE_FAMILY_FOREIGN_EXTENSION.name),
            video,
            render_node: has(&vk::EXT_PHYSICAL_DEVICE_DRM_EXTENSION.name)
                .then(|| render_node(instance, physical))
                .flatten(),
            rank: preference(properties.device_type, exports_dmabuf),
            name: unsafe { CStr::from_ptr(properties.device_name.as_ptr()) }
                .to_string_lossy()
                .into_owned(),
        })
    }

    fn open(entry: Entry, instance: Instance, selected: Candidate) -> Result<Arc<Self>, LinuxError> {
        let wants_video = selected.video.is_some();
        let created = Self::create_device(&instance, &selected, wants_video)
            .map(|device| (device, wants_video))
            .or_else(|error| {
                if wants_video {
                    Self::create_device(&instance, &selected, false).map(|device| (device, false))
                } else {
                    Err(error)
                }
            });
        let (device, video) = match created {
            Ok(created) => created,
            Err(error) => {
                unsafe { instance.destroy_instance(None) };
                return Err(gpu_error(error));
            }
        };
        let mut gpu = Self {
            _entry: entry,
            queue: unsafe { device.get_device_queue(selected.family, 0) },
            memory: unsafe { instance.get_physical_device_memory_properties(selected.physical) },
            physical: selected.physical,
            video_family: selected
                .video
                .as_ref()
                .filter(|_| video)
                .map(|(family, _)| *family),
            extensions: selected.extensions(video),
            render_node: selected.render_node,
            imports_foreign: selected.imports_foreign,
            queue_lock: QueueLock::default(),
            hardware: OnceLock::new(),
            modifiers: Vec::new(),
            name: selected.name,
            family: selected.family,
            set_layout: vk::DescriptorSetLayout::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            sampler: vk::Sampler::null(),
            device,
            instance,
        };
        gpu.build_pipeline()?;
        if selected.exports_dmabuf {
            gpu.modifiers = gpu.exportable_modifiers(selected.physical);
        }
        Ok(Arc::new(gpu))
    }

    fn create_device(
        instance: &Instance,
        selected: &Candidate,
        video: bool,
    ) -> Result<Device, vk::ErrorCode> {
        let priorities = [1.0];
        let mut families = vec![selected.family];
        if video
            && let Some((decode, _)) = &selected.video
            && *decode != selected.family
        {
            families.push(*decode);
        }
        let queues: Vec<_> = families
            .iter()
            .map(|family| {
                vk::DeviceQueueCreateInfo::builder()
                    .queue_family_index(*family)
                    .queue_priorities(&priorities)
            })
            .collect();
        let names = selected.extensions(video);
        let pointers: Vec<*const c_char> = names.iter().map(|name| name.as_ptr()).collect();
        let mut features11 = vk::PhysicalDeviceVulkan11Features::builder().sampler_ycbcr_conversion(video);
        let mut features12 = vk::PhysicalDeviceVulkan12Features::builder()
            .timeline_semaphore(video)
            .host_query_reset(video);
        let mut features13 = vk::PhysicalDeviceVulkan13Features::builder()
            .dynamic_rendering(true)
            .synchronization2(video);
        let info = vk::DeviceCreateInfo::builder()
            .queue_create_infos(&queues)
            .enabled_extension_names(&pointers)
            .push_next(&mut features11)
            .push_next(&mut features12)
            .push_next(&mut features13);
        unsafe { instance.create_device(selected.physical, &info, None) }
    }

    fn build_pipeline(&mut self) -> Result<(), LinuxError> {
        let words: Vec<u32> = SHADER
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_le_bytes(*word))
            .collect();
        let module_info = vk::ShaderModuleCreateInfo::builder()
            .code_size(SHADER.len())
            .code(&words);
        let device = &self.device;
        let module = unsafe { device.create_shader_module(&module_info, None) }.map_err(gpu_error)?;
        let bindings = [
            binding(0, vk::DescriptorType::SAMPLED_IMAGE),
            binding(1, vk::DescriptorType::SAMPLED_IMAGE),
            binding(2, vk::DescriptorType::SAMPLED_IMAGE),
            binding(3, vk::DescriptorType::SAMPLER),
            binding(4, vk::DescriptorType::UNIFORM_BUFFER),
        ];
        let layout_info = vk::DescriptorSetLayoutCreateInfo::builder().bindings(&bindings);
        self.set_layout =
            unsafe { device.create_descriptor_set_layout(&layout_info, None) }.map_err(gpu_error)?;
        let set_layouts = [self.set_layout];
        let pipeline_layout_info = vk::PipelineLayoutCreateInfo::builder().set_layouts(&set_layouts);
        self.pipeline_layout =
            unsafe { device.create_pipeline_layout(&pipeline_layout_info, None) }.map_err(gpu_error)?;
        let sampler_info = vk::SamplerCreateInfo::builder()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        self.sampler = unsafe { device.create_sampler(&sampler_info, None) }.map_err(gpu_error)?;
        let stages = [
            vk::PipelineShaderStageCreateInfo::builder()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(module)
                .name(VERTEX_ENTRY),
            vk::PipelineShaderStageCreateInfo::builder()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(module)
                .name(FRAGMENT_ENTRY),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::builder();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::builder()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::builder()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::builder()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::CLOCKWISE)
            .line_width(1.0);
        let samples =
            vk::PipelineMultisampleStateCreateInfo::builder().rasterization_samples(vk::SampleCountFlags::_1);
        let attachments =
            [vk::PipelineColorBlendAttachmentState::builder()
                .color_write_mask(vk::ColorComponentFlags::all())];
        let blend = vk::PipelineColorBlendStateCreateInfo::builder().attachments(&attachments);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::builder().dynamic_states(&dynamic_states);
        let formats = [TARGET_FORMAT];
        let mut rendering = vk::PipelineRenderingCreateInfo::builder().color_attachment_formats(&formats);
        let pipeline_info = vk::GraphicsPipelineCreateInfo::builder()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.pipeline_layout)
            .push_next(&mut rendering);
        let built =
            unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &[pipeline_info], None) };
        unsafe { device.destroy_shader_module(module, None) };
        self.pipeline = built.map_err(gpu_error)?.0[0];
        Ok(())
    }

    fn exportable_modifiers(&self, physical: vk::PhysicalDevice) -> Vec<u64> {
        let mut list = vk::DrmFormatModifierPropertiesListEXT::builder();
        let mut properties = vk::FormatProperties2::builder().push_next(&mut list);
        unsafe {
            self.instance
                .get_physical_device_format_properties2(physical, TARGET_FORMAT, &mut properties);
        }
        let mut found =
            vec![vk::DrmFormatModifierPropertiesEXT::default(); list.drm_format_modifier_count as usize];
        list.drm_format_modifier_properties = found.as_mut_ptr();
        let mut properties = vk::FormatProperties2::builder().push_next(&mut list);
        unsafe {
            self.instance
                .get_physical_device_format_properties2(physical, TARGET_FORMAT, &mut properties);
        }
        found
            .iter()
            .filter(|modifier| {
                modifier.drm_format_modifier_plane_count == 1
                    && modifier
                        .drm_format_modifier_tiling_features
                        .contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT)
                    && self.exports(physical, modifier.drm_format_modifier)
            })
            .map(|modifier| modifier.drm_format_modifier)
            .collect()
    }

    fn exports(&self, physical: vk::PhysicalDevice, modifier: u64) -> bool {
        let mut external = vk::PhysicalDeviceExternalImageFormatInfo::builder()
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut modifier_info = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::builder()
            .drm_format_modifier(modifier)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let info = vk::PhysicalDeviceImageFormatInfo2::builder()
            .format(TARGET_FORMAT)
            .type_(vk::ImageType::_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .push_next(&mut external)
            .push_next(&mut modifier_info);
        let mut external_properties = vk::ExternalImageFormatProperties::builder();
        let mut properties = vk::ImageFormatProperties2::builder().push_next(&mut external_properties);
        let queried = unsafe {
            self.instance
                .get_physical_device_image_format_properties2(physical, &info, &mut properties)
        };
        queried.is_ok()
            && external_properties
                .external_memory_properties
                .external_memory_features
                .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            self.device.device_wait_idle().ok();
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_sampler(self.sampler, None);
            self.device.destroy_pipeline_layout(self.pipeline_layout, None);
            self.device.destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

fn render_node(instance: &Instance, physical: vk::PhysicalDevice) -> Option<u32> {
    let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::builder();
    let mut properties = vk::PhysicalDeviceProperties2::builder().push_next(&mut drm);
    unsafe { instance.get_physical_device_properties2(physical, &mut properties) };
    if drm.has_render == vk::FALSE {
        return None;
    }
    u32::try_from(drm.render_minor).ok()
}

fn binding(index: u32, kind: vk::DescriptorType) -> vk::DescriptorSetLayoutBindingBuilder<'static> {
    vk::DescriptorSetLayoutBinding::builder()
        .binding(index)
        .descriptor_type(kind)
        .descriptor_count(1)
        .stage_flags(vk::ShaderStageFlags::FRAGMENT)
}

pub(super) struct Texture {
    gpu: Arc<Gpu>,
    pub(super) image: vk::Image,
    pub(super) view: vk::ImageView,
    memory: vk::DeviceMemory,
}

impl Texture {
    pub(super) fn sampled(gpu: &Arc<Gpu>, size: Size, format: vk::Format) -> Result<Self, LinuxError> {
        let info = vk::ImageCreateInfo::builder()
            .image_type(vk::ImageType::_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: size.w.max(1),
                height: size.h.max(1),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let mut texture = Self {
            gpu: Arc::clone(gpu),
            image: vk::Image::null(),
            view: vk::ImageView::null(),
            memory: vk::DeviceMemory::null(),
        };
        let device = &gpu.device;
        texture.image = unsafe { device.create_image(&info, None) }.map_err(gpu_error)?;
        let requirements = unsafe { device.get_image_memory_requirements(texture.image) };
        texture.memory = gpu.allocate(requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL, None)?;
        unsafe { device.bind_image_memory(texture.image, texture.memory, 0) }.map_err(gpu_error)?;
        texture.view = color_view(gpu, texture.image, format)?;
        Ok(texture)
    }
}

impl Drop for Texture {
    fn drop(&mut self) {
        unsafe {
            self.gpu.device.destroy_image_view(self.view, None);
            self.gpu.device.destroy_image(self.image, None);
            self.gpu.device.free_memory(self.memory, None);
        }
    }
}

pub(super) fn color_view(
    gpu: &Gpu,
    image: vk::Image,
    format: vk::Format,
) -> Result<vk::ImageView, LinuxError> {
    let info = vk::ImageViewCreateInfo::builder()
        .image(image)
        .view_type(vk::ImageViewType::_2D)
        .format(format)
        .subresource_range(color_range());
    unsafe { gpu.device.create_image_view(&info, None) }.map_err(gpu_error)
}

pub(super) fn color_range() -> vk::ImageSubresourceRangeBuilder {
    vk::ImageSubresourceRange::builder()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(0)
        .level_count(1)
        .base_array_layer(0)
        .layer_count(1)
}

pub(super) struct HostBuffer {
    gpu: Arc<Gpu>,
    pub(super) buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: *mut u8,
    capacity: usize,
}

unsafe impl Send for HostBuffer {}

impl HostBuffer {
    pub(super) fn new(
        gpu: &Arc<Gpu>,
        capacity: usize,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self, LinuxError> {
        let info = vk::BufferCreateInfo::builder()
            .size(capacity.max(1) as u64)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let device = &gpu.device;
        let mut host = Self {
            gpu: Arc::clone(gpu),
            buffer: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            mapped: ptr::null_mut(),
            capacity,
        };
        host.buffer = unsafe { device.create_buffer(&info, None) }.map_err(gpu_error)?;
        let requirements = unsafe { device.get_buffer_memory_requirements(host.buffer) };
        host.memory = gpu.allocate(
            requirements,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            None,
        )?;
        unsafe {
            device
                .bind_buffer_memory(host.buffer, host.memory, 0)
                .map_err(gpu_error)?;
            host.mapped = device
                .map_memory(host.memory, 0, requirements.size, vk::MemoryMapFlags::empty())
                .map_err(gpu_error)?
                .cast::<u8>();
        }
        Ok(host)
    }

    pub(super) const fn capacity(&self) -> usize {
        self.capacity
    }

    pub(super) fn write(&self, offset: usize, bytes: &[u8]) {
        if offset + bytes.len() <= self.capacity {
            unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), self.mapped.add(offset), bytes.len()) };
        }
    }

    pub(super) fn read(&self, length: usize) -> Vec<u8> {
        let length = length.min(self.capacity);
        unsafe { slice::from_raw_parts(self.mapped.cast_const(), length) }.to_vec()
    }
}

impl Drop for HostBuffer {
    fn drop(&mut self) {
        unsafe {
            self.gpu.device.destroy_buffer(self.buffer, None);
            self.gpu.device.free_memory(self.memory, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, thread};

    use super::*;

    fn family(flags: vk::QueueFlags) -> vk::QueueFamilyProperties {
        vk::QueueFamilyProperties {
            queue_flags: flags,
            queue_count: 1,
            ..Default::default()
        }
    }

    #[test]
    fn the_first_decode_family_serves_video_beside_a_graphics_and_compute_family() {
        let families = [
            family(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER),
            family(vk::QueueFlags::TRANSFER),
            family(vk::QueueFlags::VIDEO_DECODE_KHR | vk::QueueFlags::TRANSFER),
            family(vk::QueueFlags::VIDEO_DECODE_KHR),
        ];
        assert_eq!(video_family(&families, 0), Some(2));
    }

    #[test]
    fn a_device_without_a_decode_family_has_no_video() {
        let families = [family(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)];
        assert_eq!(video_family(&families, 0), None);
    }

    #[test]
    fn video_needs_compute_on_the_graphics_family() {
        let families = [
            family(vk::QueueFlags::GRAPHICS),
            family(vk::QueueFlags::VIDEO_DECODE_KHR),
        ];
        assert_eq!(video_family(&families, 0), None);
    }

    #[test]
    fn the_queue_lock_lets_one_holder_in_at_a_time() {
        let lock = Arc::new(QueueLock::default());
        lock.acquire();
        let waiter = {
            let lock = Arc::clone(&lock);
            thread::spawn(move || {
                lock.acquire();
                lock.release();
            })
        };
        lock.release();
        waiter.join().unwrap();
        lock.acquire();
        lock.release();
    }
}
