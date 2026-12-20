use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::atomic::{AtomicIsize, Ordering},
};

use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVMetalTexture, CVMetalTextureCache, CVMetalTextureGetTexture, CVPixelBufferGetHeightOfPlane,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidthOfPlane,
    kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange,
};
use objc2_foundation::NSString;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandBufferError, MTLCommandBufferStatus, MTLCommandEncoder,
    MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLDrawable, MTLLibrary, MTLLoadAction,
    MTLOrigin, MTLPixelFormat, MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLSamplerAddressMode, MTLSamplerDescriptor,
    MTLSamplerMinMagFilter, MTLSamplerState, MTLSize, MTLStorageMode, MTLStoreAction, MTLTexture,
    MTLTextureDescriptor, MTLTextureUsage, MTLViewport,
};
use openremote_media::{Rect, Size};

use crate::{cf, color, error::AppleError, layout, pixels::SendablePixelBuffer};

const SHADER: &str = include_str!("../generated/present.metal");
const VERTEX: &str = "present_vertex";
const FRAGMENT: &str = "present_fragment";
const TARGET_FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm;

pub(crate) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

#[derive(Debug, Clone)]
pub(crate) struct Pipeline {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
}

#[derive(Debug)]
pub(crate) struct Renderer {
    pipeline: Pipeline,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    cache: CFRetained<CVMetalTextureCache>,
    overlay: Texture,
    video: Size,
}

pub(crate) struct Frame {
    commands: CommandBuffer,
    planes: [CFRetained<CVMetalTexture>; 2],
}

impl Pipeline {
    pub(crate) fn new() -> Result<Self, AppleError> {
        let device = MTLCreateSystemDefaultDevice().ok_or(AppleError::Unavailable("Metal device"))?;
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(SHADER), None)
            .map_err(|_| AppleError::Unavailable("present shader"))?;
        let function = |name: &str| {
            library
                .newFunctionWithName(&NSString::from_str(name))
                .ok_or(AppleError::Unavailable("shader function"))
        };
        let descriptor = MTLRenderPipelineDescriptor::new();
        let vertex = function(VERTEX)?;
        let fragment = function(FRAGMENT)?;
        descriptor.setVertexFunction(Some(&vertex));
        descriptor.setFragmentFunction(Some(&fragment));
        color_attachment_format(&descriptor, TARGET_FORMAT);
        let state = device
            .newRenderPipelineStateWithDescriptor_error(&descriptor)
            .map_err(|_| AppleError::Unavailable("render pipeline"))?;
        let sampler = device
            .newSamplerStateWithDescriptor(&linear_clamp())
            .ok_or(AppleError::Unavailable("sampler"))?;
        Ok(Self {
            device,
            state,
            sampler,
        })
    }

    pub(crate) fn device(&self) -> &ProtocolObject<dyn MTLDevice> {
        &self.device
    }
}

impl Renderer {
    pub(crate) fn new(pipeline: Pipeline, video: Size) -> Result<Self, AppleError> {
        let queue = pipeline
            .device
            .newCommandQueue()
            .ok_or(AppleError::Unavailable("command queue"))?;
        let cache = texture_cache(&pipeline.device)?;
        let overlay = overlay_texture(&pipeline.device, video)?;
        clear_texture(&overlay, Rect::new(0, 0, video.w.max(1), video.h.max(1)));
        Ok(Self {
            pipeline,
            queue,
            cache,
            overlay,
            video,
        })
    }

    pub(crate) const fn video(&self) -> Size {
        self.video
    }

    pub(crate) fn upload_overlay(&self, rect: Rect, rgba: &mut [u8]) {
        for alpha in rgba.iter_mut().skip(3).step_by(4) {
            *alpha = u8::MAX;
        }
        write_texture(&self.overlay, rect, rgba);
    }

    pub(crate) fn clear_overlay(&self, rect: Rect) {
        clear_texture(&self.overlay, rect);
    }

    pub(crate) fn draw(&self, image: &SendablePixelBuffer, target: &Texture) -> Result<Frame, AppleError> {
        let commands = self
            .queue
            .commandBuffer()
            .ok_or(AppleError::Unavailable("command buffer"))?;
        let (planes, bit_depth) = self.planes(image)?;
        let luma = CVMetalTextureGetTexture(&planes[0]).ok_or(AppleError::Unavailable("luma texture"))?;
        let chroma = CVMetalTextureGetTexture(&planes[1]).ok_or(AppleError::Unavailable("chroma texture"))?;
        let surface = Size::new(to_u32(target.width()), to_u32(target.height()));
        let viewport = layout::fit(self.video, surface);
        let uniforms = uniforms(bit_depth, self.video, viewport);
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        clear_to_black(&pass, target);
        let encoder = commands
            .renderCommandEncoderWithDescriptor(&pass)
            .ok_or(AppleError::Unavailable("render encoder"))?;
        encoder.setRenderPipelineState(&self.pipeline.state);
        encoder.setViewport(metal_viewport(viewport));
        bind_and_draw(
            &encoder,
            [&luma, &chroma, &self.overlay],
            &self.pipeline.sampler,
            &uniforms,
        );
        encoder.endEncoding();
        Ok(Frame { commands, planes })
    }

    pub(crate) fn offscreen_target(&self, size: Size) -> Result<Texture, AppleError> {
        let descriptor = texture_descriptor(TARGET_FORMAT, size);
        descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        descriptor.setStorageMode(MTLStorageMode::Shared);
        self.pipeline
            .device
            .newTextureWithDescriptor(&descriptor)
            .ok_or(AppleError::Unavailable("offscreen target"))
    }

    fn planes(
        &self,
        image: &SendablePixelBuffer,
    ) -> Result<([CFRetained<CVMetalTexture>; 2], u8), AppleError> {
        let ten_bit = CVPixelBufferGetPixelFormatType(image.buffer())
            == kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange;
        let (luma_format, chroma_format, bit_depth) = if ten_bit {
            (MTLPixelFormat::R16Unorm, MTLPixelFormat::RG16Unorm, 10)
        } else {
            (MTLPixelFormat::R8Unorm, MTLPixelFormat::RG8Unorm, 8)
        };
        let luma = plane_texture(&self.cache, image, 0, luma_format)?;
        let chroma = plane_texture(&self.cache, image, 1, chroma_format)?;
        Ok(([luma, chroma], bit_depth))
    }
}

impl Frame {
    pub(crate) fn finish(self) {
        self.commands.commit();
        self.commands.waitUntilCompleted();
        if let Some(code) = failure_code(&self.commands) {
            warn_failed(code);
        }
    }

    pub(crate) fn present(
        self,
        drawable: &ProtocolObject<dyn MTLDrawable>,
        lost: impl Fn(AppleError) + 'static,
    ) {
        let Self { commands, planes } = self;
        commands.presentDrawable(drawable);
        let handler =
            block2::RcBlock::new(move |completed: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                let _ = &planes;
                match failure_code(handed_back(completed)) {
                    Some(code) if device_lost(code) => lost(AppleError::Os {
                        call: "MTLCommandBuffer",
                        status: i32::try_from(code).unwrap_or(i32::MAX),
                    }),
                    Some(code) => warn_failed(code),
                    None => {}
                }
            });
        add_completed_handler(&commands, &handler);
        commands.commit();
    }
}

pub(crate) fn read_bgra(texture: &Texture) -> Vec<u8> {
    let size = Size::new(to_u32(texture.width()), to_u32(texture.height()));
    let stride = size.w as usize * 4;
    let mut bytes = vec![0u8; stride * size.h as usize];
    read_texture(texture, size, stride, &mut bytes);
    bytes
}

fn device_lost(code: isize) -> bool {
    usize::try_from(code).is_ok_and(|code| {
        [
            MTLCommandBufferError::DeviceRemoved,
            MTLCommandBufferError::AccessRevoked,
        ]
        .contains(&MTLCommandBufferError(code))
    })
}

static LAST_WARNED: AtomicIsize = AtomicIsize::new(0);

fn warn_failed(code: isize) {
    if LAST_WARNED.swap(code, Ordering::Relaxed) != code {
        tracing::warn!(code, "a Metal command buffer failed; presentation goes on");
    }
}

fn handed_back<'a>(
    completed: NonNull<ProtocolObject<dyn MTLCommandBuffer>>,
) -> &'a ProtocolObject<dyn MTLCommandBuffer> {
    unsafe { completed.as_ref() }
}

fn failure_code(commands: &ProtocolObject<dyn MTLCommandBuffer>) -> Option<isize> {
    if commands.status() == MTLCommandBufferStatus::Error {
        commands.error().map(|error| error.code())
    } else {
        None
    }
}

fn reciprocal(extent: u32) -> f32 {
    1.0 / f32::from(u16::try_from(extent.max(1)).unwrap_or(u16::MAX))
}

fn uniforms(bit_depth: u8, video: Size, viewport: Rect) -> [u8; 64] {
    let rows = color::bt709_limited_to_rgb(bit_depth);
    let footprint = if Size::new(viewport.w, viewport.h) == video {
        [0.0; 4]
    } else {
        [reciprocal(viewport.w), reciprocal(viewport.h), 0.0, 0.0]
    };
    let mut bytes = [0u8; 64];
    for (chunk, value) in bytes
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(rows.iter().flatten().chain(footprint.iter()))
    {
        chunk.copy_from_slice(&value.to_ne_bytes());
    }
    bytes
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn metal_viewport(rect: Rect) -> MTLViewport {
    MTLViewport {
        originX: f64::from(rect.x),
        originY: f64::from(rect.y),
        width: f64::from(rect.w),
        height: f64::from(rect.h),
        znear: 0.0,
        zfar: 1.0,
    }
}

fn region(rect: Rect) -> MTLRegion {
    MTLRegion {
        origin: MTLOrigin {
            x: rect.x as usize,
            y: rect.y as usize,
            z: 0,
        },
        size: MTLSize {
            width: rect.w as usize,
            height: rect.h as usize,
            depth: 1,
        },
    }
}

fn linear_clamp() -> Retained<MTLSamplerDescriptor> {
    let descriptor = MTLSamplerDescriptor::new();
    descriptor.setMinFilter(MTLSamplerMinMagFilter::Linear);
    descriptor.setMagFilter(MTLSamplerMinMagFilter::Linear);
    descriptor.setSAddressMode(MTLSamplerAddressMode::ClampToEdge);
    descriptor.setTAddressMode(MTLSamplerAddressMode::ClampToEdge);
    descriptor
}

fn texture_descriptor(format: MTLPixelFormat, size: Size) -> Retained<MTLTextureDescriptor> {
    unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            format,
            size.w.max(1) as usize,
            size.h.max(1) as usize,
            false,
        )
    }
}

fn overlay_texture(device: &ProtocolObject<dyn MTLDevice>, video: Size) -> Result<Texture, AppleError> {
    let descriptor = texture_descriptor(MTLPixelFormat::RGBA8Unorm, video);
    descriptor.setUsage(MTLTextureUsage::ShaderRead);
    descriptor.setStorageMode(MTLStorageMode::Shared);
    device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(AppleError::Unavailable("overlay texture"))
}

fn clear_texture(texture: &Texture, rect: Rect) {
    let mut zeros = vec![0u8; rect.w as usize * rect.h as usize * 4];
    write_texture(texture, rect, &mut zeros);
}

fn write_texture(texture: &Texture, rect: Rect, rgba: &mut [u8]) {
    let Some(bytes) = NonNull::new(rgba.as_mut_ptr().cast::<c_void>()) else {
        return;
    };
    if rgba.len() == rect.w as usize * rect.h as usize * 4 {
        unsafe {
            texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                region(rect),
                0,
                bytes,
                rect.w as usize * 4,
            );
        }
    }
}

fn read_texture(texture: &Texture, size: Size, stride: usize, bytes: &mut [u8]) {
    let Some(destination) = NonNull::new(bytes.as_mut_ptr().cast::<c_void>()) else {
        return;
    };
    let whole = region(Rect::new(0, 0, size.w, size.h));
    unsafe { texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(destination, stride, whole, 0) };
}

fn color_attachment_format(descriptor: &MTLRenderPipelineDescriptor, format: MTLPixelFormat) {
    let attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setPixelFormat(format);
}

fn clear_to_black(pass: &MTLRenderPassDescriptor, target: &Texture) {
    let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setTexture(Some(target));
    attachment.setLoadAction(MTLLoadAction::Clear);
    attachment.setStoreAction(MTLStoreAction::Store);
    attachment.setClearColor(MTLClearColor {
        red: 0.0,
        green: 0.0,
        blue: 0.0,
        alpha: 1.0,
    });
}

fn bind_and_draw(
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    textures: [&Texture; 3],
    sampler: &ProtocolObject<dyn MTLSamplerState>,
    uniforms: &[u8; 64],
) {
    let Some(bytes) = NonNull::new(uniforms.as_ptr().cast_mut().cast::<c_void>()) else {
        return;
    };
    unsafe {
        for (index, texture) in textures.into_iter().enumerate() {
            encoder.setFragmentTexture_atIndex(Some(texture), index);
        }
        encoder.setFragmentSamplerState_atIndex(Some(sampler), 0);
        encoder.setFragmentBytes_length_atIndex(bytes, uniforms.len(), 0);
        encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
    }
}

fn texture_cache(
    device: &ProtocolObject<dyn MTLDevice>,
) -> Result<CFRetained<CVMetalTextureCache>, AppleError> {
    let mut cache: *mut CVMetalTextureCache = std::ptr::null_mut();
    let status = unsafe { CVMetalTextureCache::create(None, None, device, None, NonNull::from(&mut cache)) };
    AppleError::check("CVMetalTextureCacheCreate", status)?;
    cf::take_created(cache).ok_or(AppleError::Unavailable("texture cache"))
}

fn plane_texture(
    cache: &CVMetalTextureCache,
    image: &SendablePixelBuffer,
    plane: usize,
    format: MTLPixelFormat,
) -> Result<CFRetained<CVMetalTexture>, AppleError> {
    let width = CVPixelBufferGetWidthOfPlane(image.buffer(), plane);
    let height = CVPixelBufferGetHeightOfPlane(image.buffer(), plane);
    let mut texture: *mut CVMetalTexture = std::ptr::null_mut();
    let status = unsafe {
        CVMetalTextureCache::create_texture_from_image(
            None,
            cache,
            image.buffer(),
            None,
            format,
            width,
            height,
            plane,
            NonNull::from(&mut texture),
        )
    };
    AppleError::check("CVMetalTextureCacheCreateTextureFromImage", status)?;
    cf::take_created(texture).ok_or(AppleError::Unavailable("plane texture"))
}

type CompletedHandler = block2::RcBlock<dyn Fn(NonNull<ProtocolObject<dyn MTLCommandBuffer>>)>;

fn add_completed_handler(commands: &ProtocolObject<dyn MTLCommandBuffer>, handler: &CompletedHandler) {
    unsafe { commands.addCompletedHandler(block2::RcBlock::as_ptr(handler)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floats(bytes: &[u8; 64]) -> Vec<f32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_ne_bytes(*chunk))
            .collect()
    }

    #[test]
    fn only_a_removed_or_revoked_gpu_ends_presentation() {
        let cases = [
            (11, true),
            (4, true),
            (1, false),
            (2, false),
            (3, false),
            (7, false),
            (8, false),
            (9, false),
            (10, false),
            (12, false),
            (-1, false),
        ];
        for (code, lost) in cases {
            assert_eq!(device_lost(code), lost, "{code}");
        }
    }

    #[test]
    fn one_to_one_drawing_samples_without_a_footprint() {
        let values = floats(&uniforms(8, Size::new(1920, 1080), Rect::new(0, 0, 1920, 1080)));
        assert_eq!(&values[12..], &[0.0; 4]);
        assert_eq!(values[..4].to_vec(), color::bt709_limited_to_rgb(8)[0].to_vec());
    }

    #[test]
    fn scaled_drawing_samples_one_output_pixel_footprint() {
        let values = floats(&uniforms(10, Size::new(3840, 2160), Rect::new(0, 0, 1920, 1080)));
        assert_eq!(&values[12..14], &[1.0 / 1920.0, 1.0 / 1080.0]);
        assert_eq!(values[..4].to_vec(), color::bt709_limited_to_rgb(10)[0].to_vec());
    }
}
