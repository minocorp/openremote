#![allow(unsafe_code)]

use std::{mem::transmute_copy, os::raw::c_void, ptr};

use khronos_egl::{
    ATTRIB_NONE, Attrib, ClientBuffer, Context, Display, DynamicInstance, EGL1_5, Enum, Image, Int, NONE,
    OPENGL_ES_API, OPENGL_ES3_BIT, RENDERABLE_TYPE, SURFACE_TYPE,
};
use openremote_media::Size;

use crate::{error::LinuxError, frame::Memory};

const TEXTURE_2D: u32 = 0x0DE1;
const RGBA: u32 = 0x1908;
const RGBA8: u32 = 0x8058;
const UNSIGNED_BYTE: u32 = 0x1401;
const UNPACK_ROW_LENGTH: u32 = 0x0CF2;
const UNPACK_ALIGNMENT: u32 = 0x0CF5;
const READ_FRAMEBUFFER: u32 = 0x8CA8;
const DRAW_FRAMEBUFFER: u32 = 0x8CA9;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const LINEAR: u32 = 0x2601;
const NO_ERROR: u32 = 0;
const BYTES_PER_PIXEL: u32 = 4;
const GL_TEXTURE_IMAGE: Enum = 0x30B1;
const GL_TEXTURE_LEVEL: Attrib = 0x30BC;
const CONTEXT_MAJOR_VERSION: Int = 0x3098;

const CONFIG_ATTRIBUTES: [Int; 5] = [RENDERABLE_TYPE, OPENGL_ES3_BIT, SURFACE_TYPE, 0, NONE];
const CONTEXT_ATTRIBUTES: [Int; 3] = [CONTEXT_MAJOR_VERSION, 3, NONE];
const TARGET_IMAGE_ATTRIBUTES: [Attrib; 3] = [GL_TEXTURE_LEVEL, 0, ATTRIB_NONE];

type Proc = extern "system" fn();

pub(super) enum Source<'a> {
    Image(*mut c_void),
    Memory(&'a Memory),
}

struct Gl {
    gen_textures: unsafe extern "system" fn(i32, *mut u32),
    delete_textures: unsafe extern "system" fn(i32, *const u32),
    bind_texture: unsafe extern "system" fn(u32, u32),
    tex_storage: unsafe extern "system" fn(u32, i32, u32, i32, i32),
    tex_image: unsafe extern "system" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void),
    pixel_store: unsafe extern "system" fn(u32, i32),
    gen_framebuffers: unsafe extern "system" fn(i32, *mut u32),
    delete_framebuffers: unsafe extern "system" fn(i32, *const u32),
    bind_framebuffer: unsafe extern "system" fn(u32, u32),
    framebuffer_texture: unsafe extern "system" fn(u32, u32, u32, u32, i32),
    framebuffer_status: unsafe extern "system" fn(u32) -> u32,
    blit_framebuffer: unsafe extern "system" fn(i32, i32, i32, i32, i32, i32, i32, i32, u32, u32),
    finish: unsafe extern "system" fn(),
    get_error: unsafe extern "system" fn() -> u32,
    image_target_texture: unsafe extern "system" fn(u32, *mut c_void),
}

struct Target {
    size: Size,
    texture: u32,
    framebuffer: u32,
    image: Image,
}

pub(super) struct Scaler {
    gl: Gl,
    context: Context,
    target: Option<Target>,
}

pub(super) fn row_length(stride: u32, width: u32) -> Option<i32> {
    let length = stride / BYTES_PER_PIXEL;
    if !stride.is_multiple_of(BYTES_PER_PIXEL) || length < width {
        return None;
    }
    i32::try_from(length).ok()
}

pub(super) fn blit_corners(from: Size, to: Size) -> Option<[i32; 4]> {
    let extent = |value: u32| i32::try_from(value).ok().filter(|value| *value > 0);
    Some([extent(from.w)?, extent(from.h)?, extent(to.w)?, extent(to.h)?])
}

fn function<T: Copy>(egl: &DynamicInstance<EGL1_5>, name: &'static str) -> Result<T, LinuxError> {
    const { assert!(size_of::<T>() == size_of::<Proc>()) };
    let address = egl
        .get_proc_address(name)
        .ok_or(LinuxError::Unavailable("the OpenGL ES scaler"))?;
    Ok(unsafe { transmute_copy::<Proc, T>(&address) })
}

fn load(egl: &DynamicInstance<EGL1_5>) -> Result<Gl, LinuxError> {
    Ok(Gl {
        gen_textures: function(egl, "glGenTextures")?,
        delete_textures: function(egl, "glDeleteTextures")?,
        bind_texture: function(egl, "glBindTexture")?,
        tex_storage: function(egl, "glTexStorage2D")?,
        tex_image: function(egl, "glTexImage2D")?,
        pixel_store: function(egl, "glPixelStorei")?,
        gen_framebuffers: function(egl, "glGenFramebuffers")?,
        delete_framebuffers: function(egl, "glDeleteFramebuffers")?,
        bind_framebuffer: function(egl, "glBindFramebuffer")?,
        framebuffer_texture: function(egl, "glFramebufferTexture2D")?,
        framebuffer_status: function(egl, "glCheckFramebufferStatus")?,
        blit_framebuffer: function(egl, "glBlitFramebuffer")?,
        finish: function(egl, "glFinish")?,
        get_error: function(egl, "glGetError")?,
        image_target_texture: function(egl, "glEGLImageTargetTexture2DOES")?,
    })
}

impl Gl {
    fn texture(&self) -> u32 {
        let mut name = 0;
        unsafe { (self.gen_textures)(1, &raw mut name) };
        unsafe { (self.bind_texture)(TEXTURE_2D, name) };
        name
    }

    fn delete_texture(&self, name: u32) {
        unsafe { (self.delete_textures)(1, &raw const name) };
    }

    fn framebuffer(&self, binding: u32, texture: u32) -> Result<u32, LinuxError> {
        let mut name = 0;
        unsafe { (self.gen_framebuffers)(1, &raw mut name) };
        unsafe { (self.bind_framebuffer)(binding, name) };
        unsafe { (self.framebuffer_texture)(binding, COLOR_ATTACHMENT0, TEXTURE_2D, texture, 0) };
        let status = unsafe { (self.framebuffer_status)(binding) };
        if status == FRAMEBUFFER_COMPLETE {
            Ok(name)
        } else {
            self.delete_framebuffer(name);
            Err(LinuxError::failed(
                "preparing the GPU scaler",
                format!("framebuffer status {status:#x}"),
            ))
        }
    }

    fn delete_framebuffer(&self, name: u32) {
        unsafe { (self.delete_framebuffers)(1, &raw const name) };
    }

    fn storage(&self, size: Size) -> Result<(), LinuxError> {
        let [_, _, width, height] =
            blit_corners(size, size).ok_or(LinuxError::Unavailable("this frame size"))?;
        unsafe { (self.tex_storage)(TEXTURE_2D, 1, RGBA8, width, height) };
        self.check("allocating the scaled frame")
    }

    fn adopt_image(&self, image: *mut c_void) -> Result<u32, LinuxError> {
        let texture = self.texture();
        unsafe { (self.image_target_texture)(TEXTURE_2D, image) };
        self.check("importing the frame into OpenGL ES")
            .inspect_err(|_| self.delete_texture(texture))
            .map(|()| texture)
    }

    fn upload(&self, memory: &Memory) -> Result<u32, LinuxError> {
        let row =
            row_length(memory.stride, memory.size.w).ok_or(LinuxError::Unavailable("this frame stride"))?;
        let [width, height, _, _] =
            blit_corners(memory.size, memory.size).ok_or(LinuxError::Unavailable("this frame size"))?;
        let needed = (memory.stride as usize)
            .saturating_mul(memory.size.h.saturating_sub(1) as usize)
            .saturating_add(memory.size.w as usize * BYTES_PER_PIXEL as usize);
        if memory.data.len() < needed {
            return Err(LinuxError::failed(
                "uploading pixels",
                "the frame is shorter than its size says",
            ));
        }
        let texture = self.texture();
        unsafe {
            (self.pixel_store)(UNPACK_ALIGNMENT, 4);
            (self.pixel_store)(UNPACK_ROW_LENGTH, row);
            (self.tex_image)(
                TEXTURE_2D,
                0,
                RGBA8.cast_signed(),
                width,
                height,
                0,
                RGBA,
                UNSIGNED_BYTE,
                memory.data.as_ptr().cast(),
            );
            (self.pixel_store)(UNPACK_ROW_LENGTH, 0);
        }
        self.check("uploading pixels")
            .inspect_err(|_| self.delete_texture(texture))
            .map(|()| texture)
    }

    fn blit(&self, read: u32, corners: [i32; 4]) {
        let [source_width, source_height, target_width, target_height] = corners;
        unsafe {
            (self.bind_framebuffer)(READ_FRAMEBUFFER, read);
            (self.blit_framebuffer)(
                0,
                0,
                source_width,
                source_height,
                0,
                0,
                target_width,
                target_height,
                COLOR_BUFFER_BIT,
                LINEAR,
            );
            (self.finish)();
        }
    }

    fn check(&self, what: &'static str) -> Result<(), LinuxError> {
        let error = unsafe { (self.get_error)() };
        if error == NO_ERROR {
            Ok(())
        } else {
            Err(LinuxError::failed(what, format!("OpenGL ES error {error:#x}")))
        }
    }
}

impl Scaler {
    pub(super) fn open(egl: &DynamicInstance<EGL1_5>, display: Display) -> Result<Self, LinuxError> {
        egl.bind_api(OPENGL_ES_API)
            .map_err(|error| LinuxError::failed("choosing OpenGL ES", error))?;
        let config = egl
            .choose_first_config(display, &CONFIG_ATTRIBUTES)
            .map_err(|error| LinuxError::failed("choosing an OpenGL ES configuration", error))?
            .ok_or(LinuxError::Unavailable("OpenGL ES 3 on the EGL device"))?;
        let context = egl
            .create_context(display, config, None, &CONTEXT_ATTRIBUTES)
            .map_err(|error| LinuxError::failed("creating the OpenGL ES context", error))?;
        match load(egl) {
            Ok(gl) => Ok(Self {
                gl,
                context,
                target: None,
            }),
            Err(error) => {
                let _ = egl.destroy_context(display, context);
                Err(error)
            }
        }
    }

    pub(super) fn scale(
        &mut self,
        egl: &DynamicInstance<EGL1_5>,
        display: Display,
        source: &Source<'_>,
        from: Size,
        to: Size,
    ) -> Result<*mut c_void, LinuxError> {
        let corners = blit_corners(from, to).ok_or(LinuxError::Unavailable("this frame size"))?;
        egl.make_current(display, None, None, Some(self.context))
            .map_err(|error| LinuxError::failed("selecting the OpenGL ES context", error))?;
        let scaled = self.draw(egl, display, source, to, corners);
        let released = egl
            .make_current(display, None, None, None)
            .map_err(|error| LinuxError::failed("releasing the OpenGL ES context", error));
        let image = scaled?;
        released?;
        Ok(image)
    }

    fn draw(
        &mut self,
        egl: &DynamicInstance<EGL1_5>,
        display: Display,
        source: &Source<'_>,
        to: Size,
        corners: [i32; 4],
    ) -> Result<*mut c_void, LinuxError> {
        if self.target.as_ref().is_some_and(|target| target.size != to) {
            self.forget_target(egl, display);
        }
        let target = match self.target.take() {
            Some(target) => target,
            None => self.target_of(egl, display, to)?,
        };
        let image = target.image.as_ptr();
        let framebuffer = target.framebuffer;
        self.target = Some(target);
        let texture = match source {
            Source::Image(image) => self.gl.adopt_image(*image)?,
            Source::Memory(memory) => self.gl.upload(memory)?,
        };
        let read = self.gl.framebuffer(READ_FRAMEBUFFER, texture);
        let drawn = read.and_then(|read| {
            unsafe { (self.gl.bind_framebuffer)(DRAW_FRAMEBUFFER, framebuffer) };
            self.gl.blit(read, corners);
            self.gl.delete_framebuffer(read);
            self.gl.check("scaling the frame on the GPU")
        });
        self.gl.delete_texture(texture);
        drawn.map(|()| image)
    }

    fn target_of(
        &self,
        egl: &DynamicInstance<EGL1_5>,
        display: Display,
        size: Size,
    ) -> Result<Target, LinuxError> {
        let texture = self.gl.texture();
        let prepared = self
            .gl
            .storage(size)
            .and_then(|()| self.gl.framebuffer(DRAW_FRAMEBUFFER, texture));
        let framebuffer = match prepared {
            Ok(framebuffer) => framebuffer,
            Err(error) => {
                self.gl.delete_texture(texture);
                return Err(error);
            }
        };
        let buffer = unsafe { ClientBuffer::from_ptr(ptr::without_provenance_mut(texture as usize)) };
        match egl.create_image(
            display,
            self.context,
            GL_TEXTURE_IMAGE,
            buffer,
            &TARGET_IMAGE_ATTRIBUTES,
        ) {
            Ok(image) => Ok(Target {
                size,
                texture,
                framebuffer,
                image,
            }),
            Err(error) => {
                self.gl.delete_framebuffer(framebuffer);
                self.gl.delete_texture(texture);
                Err(LinuxError::failed("sharing the scaled frame with CUDA", error))
            }
        }
    }

    fn forget_target(&mut self, egl: &DynamicInstance<EGL1_5>, display: Display) {
        if let Some(target) = self.target.take() {
            let _ = egl.destroy_image(display, target.image);
            self.gl.delete_framebuffer(target.framebuffer);
            self.gl.delete_texture(target.texture);
        }
    }

    pub(super) fn close(mut self, egl: &DynamicInstance<EGL1_5>, display: Display) {
        if let Some(target) = self.target.take() {
            let _ = egl.destroy_image(display, target.image);
        }
        let _ = egl.destroy_context(display, self.context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stride_becomes_the_row_length_in_pixels_when_it_holds_whole_pixels() {
        let cases = [
            (7_680, 1_920, Some(1_920)),
            (8_192, 1_920, Some(2_048)),
            (7_682, 1_920, None),
            (7_676, 1_920, None),
            (0, 0, Some(0)),
        ];
        for (stride, width, expected) in cases {
            assert_eq!(row_length(stride, width), expected, "{stride} {width}");
        }
    }

    #[test]
    fn the_whole_frame_is_stretched_onto_the_whole_target() {
        assert_eq!(
            blit_corners(Size::new(3_840, 2_160), Size::new(1_920, 1_080)),
            Some([3_840, 2_160, 1_920, 1_080])
        );
        assert_eq!(
            blit_corners(Size::new(1_280, 720), Size::new(1_920, 1_080)),
            Some([1_280, 720, 1_920, 1_080])
        );
    }

    #[test]
    fn an_empty_or_oversized_frame_cannot_be_scaled() {
        assert_eq!(blit_corners(Size::new(0, 720), Size::new(1_920, 1_080)), None);
        assert_eq!(blit_corners(Size::new(1_280, 720), Size::new(1_920, 0)), None);
        assert_eq!(
            blit_corners(Size::new(u32::MAX, 720), Size::new(1_920, 1_080)),
            None
        );
    }

    #[test]
    fn the_scaler_asks_for_an_opengl_es_3_context_and_level_zero_of_the_target() {
        assert_eq!(CONFIG_ATTRIBUTES, [0x3040, 0x40, 0x3033, 0, 0x3038]);
        assert_eq!(CONTEXT_ATTRIBUTES, [0x3098, 3, 0x3038]);
        assert_eq!(TARGET_IMAGE_ATTRIBUTES, [0x30BC, 0, 0x3038]);
    }
}
