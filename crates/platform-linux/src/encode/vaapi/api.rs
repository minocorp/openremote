#![allow(unsafe_code)]

use std::{
    ffi::CStr,
    fs::{File, OpenOptions},
    mem::size_of,
    os::{
        fd::AsRawFd,
        raw::{c_int, c_void},
    },
    path::Path,
    ptr, slice,
};

use libloading::Library;
use openremote_media::{Rect, Size};
use rustix::fs::{SeekFrom, seek};

use super::{format::Upload, sys};
use crate::{
    encode::convert::{copy_rows, index},
    error::LinuxError,
    frame::{Dmabuf, Memory},
};

const LIBVA: &str = "libva.so.2";
const LIBVA_DRM: &str = "libva-drm.so.2";
const MAX_PLANES: usize = 4;
const BACKGROUND: u32 = 0xff00_0000;
const BYTES_PER_PIXEL: u32 = 4;
const BT709: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Conversion {
    RgbToLimitedYuv,
    RgbToRgb,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Misc<T> {
    kind: u32,
    payload: T,
}

pub(super) struct Va {
    api: sys::VaApi,
    display: sys::VADisplay,
    _node: File,
    _drm: Library,
}

unsafe impl Send for Va {}

fn status_error(api: &sys::VaApi, what: &'static str, status: sys::VAStatus) -> LinuxError {
    let text = unsafe { api.vaErrorStr(status) };
    let reason = if text.is_null() {
        format!("status {status}")
    } else {
        unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
    };
    LinuxError::failed(what, reason)
}

fn count(value: usize) -> c_int {
    c_int::try_from(value).unwrap_or(c_int::MAX)
}

fn unsigned(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn signed_bits(value: u32) -> i32 {
    i32::from_ne_bytes(value.to_ne_bytes())
}

fn integer_attribute(kind: sys::VASurfaceAttribType, value: u32) -> sys::VASurfaceAttrib {
    sys::VASurfaceAttrib {
        type_: kind,
        flags: sys::VA_SURFACE_ATTRIB_SETTABLE,
        value: sys::VAGenericValue {
            type_: sys::VAGenericValueType_VAGenericValueTypeInteger,
            value: sys::_VAGenericValue__bindgen_ty_1 {
                i: signed_bits(value),
            },
        },
    }
}

fn pointer_attribute(kind: sys::VASurfaceAttribType, value: *mut c_void) -> sys::VASurfaceAttrib {
    sys::VASurfaceAttrib {
        type_: kind,
        flags: sys::VA_SURFACE_ATTRIB_SETTABLE,
        value: sys::VAGenericValue {
            type_: sys::VAGenericValueType_VAGenericValueTypePointer,
            value: sys::_VAGenericValue__bindgen_ty_1 { p: value },
        },
    }
}

fn rectangle(rect: Rect) -> sys::VARectangle {
    sys::VARectangle {
        x: i16::try_from(rect.x).unwrap_or(i16::MAX),
        y: i16::try_from(rect.y).unwrap_or(i16::MAX),
        width: u16::try_from(rect.w).unwrap_or(u16::MAX),
        height: u16::try_from(rect.h).unwrap_or(u16::MAX),
    }
}

impl Va {
    pub(super) fn open(node: &Path) -> Result<Self, LinuxError> {
        let api =
            unsafe { sys::VaApi::new(LIBVA) }.map_err(|error| LinuxError::failed("loading libva", error))?;
        let drm = unsafe { Library::new(LIBVA_DRM) }
            .map_err(|error| LinuxError::failed("loading libva-drm", error))?;
        let get_display =
            *unsafe { drm.get::<unsafe extern "C" fn(c_int) -> sys::VADisplay>(b"vaGetDisplayDRM\0") }
                .map_err(|error| LinuxError::failed("loading vaGetDisplayDRM", error))?;
        let file = OpenOptions::new().read(true).write(true).open(node)?;
        let display = unsafe { get_display(file.as_raw_fd()) };
        if display.is_null() {
            return Err(LinuxError::Unavailable("a VA-API display"));
        }
        let (mut major, mut minor) = (0, 0);
        let status = unsafe { api.vaInitialize(display, &raw mut major, &raw mut minor) };
        if status != 0 {
            return Err(status_error(&api, "initialising VA-API", status));
        }
        Ok(Self {
            api,
            display,
            _node: file,
            _drm: drm,
        })
    }

    fn check(&self, what: &'static str, status: sys::VAStatus) -> Result<(), LinuxError> {
        if status == 0 {
            Ok(())
        } else {
            Err(status_error(&self.api, what, status))
        }
    }

    pub(super) fn vendor(&self) -> String {
        let text = unsafe { self.api.vaQueryVendorString(self.display) };
        if text.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
        }
    }

    pub(super) fn entrypoints(&self, profile: sys::VAProfile) -> Result<Vec<sys::VAEntrypoint>, LinuxError> {
        let capacity = unsafe { self.api.vaMaxNumEntrypoints(self.display) };
        let mut list = vec![0; usize::try_from(capacity).unwrap_or(0)];
        let mut found = 0;
        let status = unsafe {
            self.api
                .vaQueryConfigEntrypoints(self.display, profile, list.as_mut_ptr(), &raw mut found)
        };
        self.check("listing the encoder entrypoints", status)?;
        list.truncate(usize::try_from(found).unwrap_or(0));
        Ok(list)
    }

    pub(super) fn attribute(
        &self,
        profile: sys::VAProfile,
        entrypoint: sys::VAEntrypoint,
        kind: sys::VAConfigAttribType,
    ) -> Result<Option<u32>, LinuxError> {
        let mut attribute = sys::VAConfigAttrib {
            type_: kind,
            value: 0,
        };
        let status = unsafe {
            self.api
                .vaGetConfigAttributes(self.display, profile, entrypoint, &raw mut attribute, 1)
        };
        self.check("reading an encoder attribute", status)?;
        Ok((attribute.value != sys::VA_ATTRIB_NOT_SUPPORTED).then_some(attribute.value))
    }

    pub(super) fn create_config(
        &self,
        profile: sys::VAProfile,
        entrypoint: sys::VAEntrypoint,
        attributes: &[(sys::VAConfigAttribType, u32)],
    ) -> Result<u32, LinuxError> {
        let mut list: Vec<sys::VAConfigAttrib> = attributes
            .iter()
            .map(|&(type_, value)| sys::VAConfigAttrib { type_, value })
            .collect();
        let mut id = sys::VA_INVALID_ID;
        let status = unsafe {
            self.api.vaCreateConfig(
                self.display,
                profile,
                entrypoint,
                list.as_mut_ptr(),
                count(list.len()),
                &raw mut id,
            )
        };
        self.check("creating the encoder configuration", status)?;
        Ok(id)
    }

    pub(super) fn destroy_config(&self, config: u32) {
        unsafe { self.api.vaDestroyConfig(self.display, config) };
    }

    pub(super) fn create_context(
        &self,
        config: u32,
        size: Size,
        targets: &mut [u32],
    ) -> Result<u32, LinuxError> {
        let mut id = sys::VA_INVALID_ID;
        let status = unsafe {
            self.api.vaCreateContext(
                self.display,
                config,
                signed(size.w),
                signed(size.h),
                signed(sys::VA_PROGRESSIVE),
                targets.as_mut_ptr(),
                count(targets.len()),
                &raw mut id,
            )
        };
        self.check("creating the encoder context", status)?;
        Ok(id)
    }

    pub(super) fn destroy_context(&self, context: u32) {
        unsafe { self.api.vaDestroyContext(self.display, context) };
    }

    pub(super) fn create_surface(
        &self,
        rt_format: u32,
        size: Size,
        fourcc: Option<u32>,
    ) -> Result<u32, LinuxError> {
        let mut attributes: Vec<sys::VASurfaceAttrib> = fourcc
            .map(|fourcc| integer_attribute(sys::VASurfaceAttribType_VASurfaceAttribPixelFormat, fourcc))
            .into_iter()
            .collect();
        let mut id = sys::VA_INVALID_SURFACE;
        let status = unsafe {
            self.api.vaCreateSurfaces(
                self.display,
                rt_format,
                size.w,
                size.h,
                &raw mut id,
                1,
                attributes.as_mut_ptr(),
                unsigned(attributes.len()),
            )
        };
        self.check("creating a surface", status)?;
        Ok(id)
    }

    pub(super) fn import_dmabuf(&self, dmabuf: &Dmabuf, va_fourcc: u32) -> Result<u32, LinuxError> {
        if dmabuf.planes.is_empty() || dmabuf.planes.len() > MAX_PLANES {
            return Err(LinuxError::Unavailable("this dmabuf layout"));
        }
        let mut descriptor = sys::VADRMPRIMESurfaceDescriptor {
            fourcc: va_fourcc,
            width: dmabuf.size.w,
            height: dmabuf.size.h,
            num_objects: unsigned(dmabuf.planes.len()),
            num_layers: 1,
            ..Default::default()
        };
        descriptor.layers[0].drm_format = dmabuf.fourcc;
        descriptor.layers[0].num_planes = unsigned(dmabuf.planes.len());
        for (slot, plane) in dmabuf.planes.iter().enumerate() {
            let fallback = u64::from(plane.offset) + u64::from(plane.stride) * u64::from(dmabuf.size.h);
            let length = seek(&plane.fd, SeekFrom::End(0)).unwrap_or(fallback);
            descriptor.objects[slot].fd = plane.fd.as_raw_fd();
            descriptor.objects[slot].size = u32::try_from(length).unwrap_or(u32::MAX);
            descriptor.objects[slot].drm_format_modifier = dmabuf.modifier;
            descriptor.layers[0].object_index[slot] = unsigned(slot);
            descriptor.layers[0].offset[slot] = plane.offset;
            descriptor.layers[0].pitch[slot] = plane.stride;
        }
        let mut attributes = [
            integer_attribute(
                sys::VASurfaceAttribType_VASurfaceAttribMemoryType,
                sys::VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2,
            ),
            pointer_attribute(
                sys::VASurfaceAttribType_VASurfaceAttribExternalBufferDescriptor,
                (&raw mut descriptor).cast(),
            ),
        ];
        let mut id = sys::VA_INVALID_SURFACE;
        let status = unsafe {
            self.api.vaCreateSurfaces(
                self.display,
                sys::VA_RT_FORMAT_RGB32,
                dmabuf.size.w,
                dmabuf.size.h,
                &raw mut id,
                1,
                attributes.as_mut_ptr(),
                unsigned(attributes.len()),
            )
        };
        self.check("importing a dmabuf", status)?;
        Ok(id)
    }

    pub(super) fn destroy_surface(&self, surface: u32) {
        let mut id = surface;
        unsafe { self.api.vaDestroySurfaces(self.display, &raw mut id, 1) };
    }

    pub(super) fn create_buffer<T: Copy>(
        &self,
        context: u32,
        kind: sys::VABufferType,
        value: &T,
    ) -> Result<u32, LinuxError> {
        let mut id = sys::VA_INVALID_ID;
        let status = unsafe {
            self.api.vaCreateBuffer(
                self.display,
                context,
                kind,
                unsigned(size_of::<T>()),
                1,
                ptr::from_ref(value).cast_mut().cast(),
                &raw mut id,
            )
        };
        self.check("creating a parameter buffer", status)?;
        Ok(id)
    }

    pub(super) fn create_misc<T: Copy>(
        &self,
        context: u32,
        kind: sys::VAEncMiscParameterType,
        payload: T,
    ) -> Result<u32, LinuxError> {
        self.create_buffer(
            context,
            sys::VABufferType_VAEncMiscParameterBufferType,
            &Misc { kind, payload },
        )
    }

    pub(super) fn create_bytes(
        &self,
        context: u32,
        kind: sys::VABufferType,
        bytes: &[u8],
    ) -> Result<u32, LinuxError> {
        let mut id = sys::VA_INVALID_ID;
        let status = unsafe {
            self.api.vaCreateBuffer(
                self.display,
                context,
                kind,
                unsigned(bytes.len()),
                1,
                bytes.as_ptr().cast_mut().cast(),
                &raw mut id,
            )
        };
        self.check("creating a data buffer", status)?;
        Ok(id)
    }

    pub(super) fn create_coded_buffer(&self, context: u32, capacity: u32) -> Result<u32, LinuxError> {
        let mut id = sys::VA_INVALID_ID;
        let status = unsafe {
            self.api.vaCreateBuffer(
                self.display,
                context,
                sys::VABufferType_VAEncCodedBufferType,
                capacity,
                1,
                ptr::null_mut(),
                &raw mut id,
            )
        };
        self.check("creating the coded buffer", status)?;
        Ok(id)
    }

    pub(super) fn destroy_buffer(&self, buffer: u32) {
        unsafe { self.api.vaDestroyBuffer(self.display, buffer) };
    }

    pub(super) fn render(&self, context: u32, target: u32, buffers: &mut [u32]) -> Result<(), LinuxError> {
        let begun = unsafe { self.api.vaBeginPicture(self.display, context, target) };
        self.check("beginning a picture", begun)?;
        let rendered = unsafe {
            self.api
                .vaRenderPicture(self.display, context, buffers.as_mut_ptr(), count(buffers.len()))
        };
        let ended = unsafe { self.api.vaEndPicture(self.display, context) };
        self.check("rendering a picture", rendered)?;
        self.check("ending a picture", ended)
    }

    pub(super) fn sync(&self, surface: u32) -> Result<(), LinuxError> {
        let status = unsafe { self.api.vaSyncSurface(self.display, surface) };
        self.check("waiting for the GPU", status)
    }

    pub(super) fn read_coded(&self, buffer: u32) -> Result<Vec<u8>, LinuxError> {
        let mut mapped: *mut c_void = ptr::null_mut();
        let status = unsafe { self.api.vaMapBuffer(self.display, buffer, &raw mut mapped) };
        self.check("mapping the coded buffer", status)?;
        let mut out = Vec::new();
        let mut segment = mapped.cast::<sys::VACodedBufferSegment>().cast_const();
        while let Some(current) = unsafe { segment.as_ref() } {
            if !current.buf.is_null() {
                out.extend_from_slice(unsafe {
                    slice::from_raw_parts(current.buf.cast::<u8>().cast_const(), index(current.size))
                });
            }
            segment = current.next.cast::<sys::VACodedBufferSegment>().cast_const();
        }
        let unmapped = unsafe { self.api.vaUnmapBuffer(self.display, buffer) };
        self.check("unmapping the coded buffer", unmapped)?;
        Ok(out)
    }

    pub(super) fn image_fourccs(&self) -> Result<Vec<u32>, LinuxError> {
        Ok(self.image_formats()?.iter().map(|format| format.fourcc).collect())
    }

    fn image_formats(&self) -> Result<Vec<sys::VAImageFormat>, LinuxError> {
        let capacity = unsafe { self.api.vaMaxNumImageFormats(self.display) };
        let mut list = vec![sys::VAImageFormat::default(); usize::try_from(capacity).unwrap_or(0)];
        let mut found = 0;
        let status = unsafe {
            self.api
                .vaQueryImageFormats(self.display, list.as_mut_ptr(), &raw mut found)
        };
        self.check("listing the image formats", status)?;
        list.truncate(usize::try_from(found).unwrap_or(0));
        Ok(list)
    }

    fn create_image(&self, fourcc: u32, size: Size) -> Result<sys::VAImage, LinuxError> {
        let mut format = self
            .image_formats()?
            .into_iter()
            .find(|format| format.fourcc == fourcc)
            .ok_or(LinuxError::Unavailable("this image format"))?;
        let mut image = sys::VAImage::default();
        let status = unsafe {
            self.api.vaCreateImage(
                self.display,
                &raw mut format,
                signed(size.w),
                signed(size.h),
                &raw mut image,
            )
        };
        self.check("creating an image", status)?;
        Ok(image)
    }

    fn with_mapped_image<R>(
        &self,
        image: &sys::VAImage,
        use_bytes: impl FnOnce(&mut [u8]) -> R,
    ) -> Result<R, LinuxError> {
        let mut mapped: *mut c_void = ptr::null_mut();
        let status = unsafe { self.api.vaMapBuffer(self.display, image.buf, &raw mut mapped) };
        self.check("mapping an image", status)?;
        let bytes = unsafe { slice::from_raw_parts_mut(mapped.cast::<u8>(), index(image.data_size)) };
        let result = use_bytes(bytes);
        let unmapped = unsafe { self.api.vaUnmapBuffer(self.display, image.buf) };
        self.check("unmapping an image", unmapped)?;
        Ok(result)
    }

    fn destroy_image(&self, image: &sys::VAImage) {
        unsafe { self.api.vaDestroyImage(self.display, image.image_id) };
    }

    pub(super) fn put_memory(&self, surface: u32, memory: &Memory, upload: Upload) -> Result<(), LinuxError> {
        let image = self.create_image(upload.va_fourcc, memory.size)?;
        let offset = index(image.offsets[0]);
        let pitch = index(image.pitches[0]);
        let row_bytes = index(memory.size.w.saturating_mul(BYTES_PER_PIXEL));
        let filled = self.with_mapped_image(&image, |bytes| {
            if let Some(target) = bytes.get_mut(offset..) {
                copy_rows(
                    &memory.data,
                    index(memory.stride),
                    target,
                    pitch,
                    row_bytes,
                    upload.opaque,
                );
            }
        });
        let put = filled.and_then(|()| {
            let status = unsafe {
                self.api.vaPutImage(
                    self.display,
                    surface,
                    image.image_id,
                    0,
                    0,
                    memory.size.w,
                    memory.size.h,
                    0,
                    0,
                    memory.size.w,
                    memory.size.h,
                )
            };
            self.check("uploading pixels", status)
        });
        self.destroy_image(&image);
        put
    }

    pub(super) fn download(
        &self,
        surface: u32,
        fourcc: u32,
        size: Size,
    ) -> Result<(Vec<u8>, usize), LinuxError> {
        let image = self.create_image(fourcc, size)?;
        let status = unsafe {
            self.api
                .vaGetImage(self.display, surface, 0, 0, size.w, size.h, image.image_id)
        };
        let pitch = index(image.pitches[0]);
        let offset = index(image.offsets[0]);
        let copied = self
            .check("reading pixels back", status)
            .and_then(|()| self.with_mapped_image(&image, |bytes| bytes.get(offset..).map(<[u8]>::to_vec)));
        self.destroy_image(&image);
        let data = copied?.ok_or(LinuxError::failed("reading pixels back", "the image is empty"))?;
        Ok((data, pitch))
    }

    pub(super) fn convert(
        &self,
        context: u32,
        input: (u32, Rect),
        output: (u32, Rect),
        conversion: Conversion,
    ) -> Result<(), LinuxError> {
        let (source, source_region) = (input.0, rectangle(input.1));
        let (target, target_region) = (output.0, rectangle(output.1));
        let (output_standard, output_properties) = match conversion {
            Conversion::RgbToLimitedYuv => (
                sys::_VAProcColorStandardType_VAProcColorStandardBT709,
                sys::VAProcColorProperties {
                    color_range: range(sys::VA_SOURCE_RANGE_REDUCED),
                    colour_primaries: BT709,
                    matrix_coefficients: BT709,
                    ..Default::default()
                },
            ),
            Conversion::RgbToRgb => (
                sys::_VAProcColorStandardType_VAProcColorStandardNone,
                sys::VAProcColorProperties {
                    color_range: range(sys::VA_SOURCE_RANGE_FULL),
                    ..Default::default()
                },
            ),
        };
        let scaling = input.1.w != output.1.w || input.1.h != output.1.h;
        let params = sys::VAProcPipelineParameterBuffer {
            surface: source,
            surface_region: &raw const source_region,
            output_region: &raw const target_region,
            output_background_color: BACKGROUND,
            surface_color_standard: sys::_VAProcColorStandardType_VAProcColorStandardNone,
            output_color_standard: output_standard,
            filter_flags: if scaling { sys::VA_FILTER_SCALING_HQ } else { 0 },
            input_color_properties: sys::VAProcColorProperties {
                color_range: range(sys::VA_SOURCE_RANGE_FULL),
                ..Default::default()
            },
            output_color_properties: output_properties,
            ..Default::default()
        };
        let buffer = self.create_buffer(
            context,
            sys::VABufferType_VAProcPipelineParameterBufferType,
            &params,
        )?;
        let rendered = self.render(context, target, &mut [buffer]);
        self.destroy_buffer(buffer);
        rendered
    }
}

fn range(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(0)
}

fn signed(value: u32) -> c_int {
    c_int::try_from(value).unwrap_or(c_int::MAX)
}

impl Drop for Va {
    fn drop(&mut self) {
        unsafe { self.api.vaTerminate(self.display) };
    }
}
