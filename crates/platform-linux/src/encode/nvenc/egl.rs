#![allow(unsafe_code)]

use std::{
    ffi::{CStr, c_char},
    mem::transmute,
    os::{fd::AsRawFd, raw::c_void},
    path::Path,
    ptr,
};

use khronos_egl::{ATTRIB_NONE, ClientBuffer, Context, Display, DynamicInstance, EGL1_5, Int};

use openremote_media::Size;

use super::scale::{Scaler, Source};
use crate::{
    error::LinuxError,
    frame::{Dmabuf, INVALID_MODIFIER, Pixels},
};

const PLATFORM_DEVICE: u32 = 0x313F;
const LINUX_DMA_BUF: u32 = 0x3270;
const DRM_DEVICE_FILE: Int = 0x3233;
const MAX_DEVICES: usize = 16;
const WIDTH: usize = 0x3057;
const HEIGHT: usize = 0x3056;
const DRM_FOURCC: usize = 0x3271;
const PLANE0_FD: usize = 0x3272;
const PLANE0_OFFSET: usize = 0x3273;
const PLANE0_PITCH: usize = 0x3274;
const PLANE0_MODIFIER_LOW: usize = 0x3443;
const PLANE0_MODIFIER_HIGH: usize = 0x3444;

type QueryDevices = unsafe extern "system" fn(Int, *mut *mut c_void, *mut Int) -> u32;
type QueryDeviceString = unsafe extern "system" fn(*mut c_void, Int) -> *const c_char;

pub(super) struct Importer {
    egl: DynamicInstance<EGL1_5>,
    display: Display,
    scaler: Option<Scaler>,
}

unsafe impl Send for Importer {}

pub(super) fn image_attributes(dmabuf: &Dmabuf, fd: usize) -> Result<Vec<usize>, LinuxError> {
    let [plane] = dmabuf.planes.as_slice() else {
        return Err(LinuxError::Unavailable("this dmabuf layout"));
    };
    let mut attributes = vec![
        WIDTH,
        usize::try_from(dmabuf.size.w).unwrap_or(0),
        HEIGHT,
        usize::try_from(dmabuf.size.h).unwrap_or(0),
        DRM_FOURCC,
        usize::try_from(dmabuf.fourcc).unwrap_or(0),
        PLANE0_FD,
        fd,
        PLANE0_OFFSET,
        usize::try_from(plane.offset).unwrap_or(0),
        PLANE0_PITCH,
        usize::try_from(plane.stride).unwrap_or(0),
    ];
    if dmabuf.modifier != INVALID_MODIFIER {
        attributes.extend([
            PLANE0_MODIFIER_LOW,
            usize::try_from(dmabuf.modifier & 0xffff_ffff).unwrap_or(0),
            PLANE0_MODIFIER_HIGH,
            usize::try_from(dmabuf.modifier >> 32).unwrap_or(0),
        ]);
    }
    attributes.push(ATTRIB_NONE);
    Ok(attributes)
}

impl Importer {
    pub(super) fn open(card: Option<&Path>) -> Result<Self, LinuxError> {
        let egl = unsafe { DynamicInstance::<EGL1_5>::load_required() }
            .map_err(|error| LinuxError::failed("loading EGL", error))?;
        let devices = unsafe { Self::devices(&egl) }?;
        let wanted = card.and_then(Path::to_str);
        let chosen = devices
            .iter()
            .copied()
            .find(|device| {
                wanted.is_some() && unsafe { Self::device_file(&egl, *device) }.as_deref() == wanted
            })
            .or_else(|| devices.first().copied())
            .ok_or(LinuxError::Unavailable("an EGL device"))?;
        let display = unsafe { egl.get_platform_display(PLATFORM_DEVICE, chosen, &[ATTRIB_NONE]) }
            .map_err(|error| LinuxError::failed("opening the EGL display", error))?;
        egl.initialize(display)
            .map_err(|error| LinuxError::failed("initialising EGL", error))?;
        Ok(Self {
            egl,
            display,
            scaler: None,
        })
    }

    unsafe fn devices(egl: &DynamicInstance<EGL1_5>) -> Result<Vec<*mut c_void>, LinuxError> {
        let query = egl
            .get_proc_address("eglQueryDevicesEXT")
            .ok_or(LinuxError::Unavailable("EGL device enumeration"))?;
        let query: QueryDevices = unsafe { transmute(query) };
        let mut devices = vec![ptr::null_mut(); MAX_DEVICES];
        let mut found = 0;
        let capacity = Int::try_from(MAX_DEVICES).unwrap_or(0);
        if unsafe { query(capacity, devices.as_mut_ptr(), &raw mut found) } == 0 {
            return Err(LinuxError::Unavailable("EGL device enumeration"));
        }
        devices.truncate(usize::try_from(found).unwrap_or(0));
        Ok(devices)
    }

    unsafe fn device_file(egl: &DynamicInstance<EGL1_5>, device: *mut c_void) -> Option<String> {
        let query = egl.get_proc_address("eglQueryDeviceStringEXT")?;
        let query: QueryDeviceString = unsafe { transmute(query) };
        let text = unsafe { query(device, DRM_DEVICE_FILE) };
        (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned())
    }

    pub(super) fn with_image<R>(
        &self,
        dmabuf: &Dmabuf,
        work: impl FnOnce(*mut c_void) -> Result<R, LinuxError>,
    ) -> Result<R, LinuxError> {
        let plane = dmabuf
            .planes
            .first()
            .ok_or(LinuxError::Unavailable("this dmabuf layout"))?;
        let attributes = image_attributes(dmabuf, usize::try_from(plane.fd.as_raw_fd()).unwrap_or(0))?;
        let context = unsafe { Context::from_ptr(khronos_egl::NO_CONTEXT) };
        let no_buffer = unsafe { ClientBuffer::from_ptr(ptr::null_mut()) };
        let image = self
            .egl
            .create_image(self.display, context, LINUX_DMA_BUF, no_buffer, &attributes)
            .map_err(|error| LinuxError::failed("importing the dmabuf into EGL", error))?;
        let result = work(image.as_ptr());
        let destroyed = self
            .egl
            .destroy_image(self.display, image)
            .map_err(|error| LinuxError::failed("releasing the EGL image", error));
        let value = result?;
        destroyed?;
        Ok(value)
    }

    pub(super) fn with_scaled<R>(
        &mut self,
        pixels: &Pixels,
        size: Size,
        work: impl FnOnce(*mut c_void) -> Result<R, LinuxError>,
    ) -> Result<R, LinuxError> {
        let mut scaler = match self.scaler.take() {
            Some(scaler) => scaler,
            None => Scaler::open(&self.egl, self.display)?,
        };
        let from = pixels.size();
        let drawn = match pixels {
            Pixels::Dmabuf(dmabuf) => self.with_image(dmabuf, |image| {
                scaler.scale(&self.egl, self.display, &Source::Image(image), from, size)
            }),
            Pixels::Memory(memory) => {
                scaler.scale(&self.egl, self.display, &Source::Memory(memory), from, size)
            }
        };
        self.scaler = Some(scaler);
        work(drawn?)
    }
}

impl Drop for Importer {
    fn drop(&mut self) {
        if let Some(scaler) = self.scaler.take() {
            scaler.close(&self.egl, self.display);
        }
        let _ = self.egl.terminate(self.display);
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use openremote_media::Size;

    use super::*;
    use crate::frame::{LINEAR_MODIFIER, Plane, XRGB8888};

    fn dmabuf(modifier: u64, planes: usize) -> Dmabuf {
        Dmabuf {
            size: Size::new(1920, 1080),
            fourcc: XRGB8888,
            modifier,
            planes: (0..planes)
                .map(|_| Plane {
                    fd: File::open("/dev/null").unwrap().into(),
                    offset: 256,
                    stride: 7680,
                })
                .collect(),
        }
    }

    #[test]
    fn a_dmabuf_becomes_the_attribute_list_of_the_import_extension() {
        let attributes = image_attributes(&dmabuf(LINEAR_MODIFIER, 1), 9).unwrap();
        assert_eq!(&attributes[..4], &[WIDTH, 1920, HEIGHT, 1080]);
        assert_eq!(&attributes[4..6], &[DRM_FOURCC, 0x3432_5258]);
        assert_eq!(
            &attributes[6..12],
            &[PLANE0_FD, 9, PLANE0_OFFSET, 256, PLANE0_PITCH, 7680]
        );
        assert_eq!(
            &attributes[12..],
            &[PLANE0_MODIFIER_LOW, 0, PLANE0_MODIFIER_HIGH, 0, ATTRIB_NONE]
        );
    }

    #[test]
    fn a_tiled_modifier_is_split_into_two_halves() {
        let attributes = image_attributes(&dmabuf(0x0300_0000_0000_0001, 1), 3).unwrap();
        assert_eq!(attributes[13], 1);
        assert_eq!(attributes[15], 0x0300_0000);
    }

    #[test]
    fn an_implicit_modifier_is_left_out_of_the_list() {
        let attributes = image_attributes(&dmabuf(INVALID_MODIFIER, 1), 3).unwrap();
        assert_eq!(attributes.len(), 13);
        assert_eq!(attributes.last(), Some(&ATTRIB_NONE));
    }

    #[test]
    fn only_single_plane_layouts_are_imported() {
        assert!(image_attributes(&dmabuf(LINEAR_MODIFIER, 2), 3).is_err());
        assert!(image_attributes(&dmabuf(LINEAR_MODIFIER, 0), 3).is_err());
    }
}
