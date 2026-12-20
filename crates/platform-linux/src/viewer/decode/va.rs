#![allow(unsafe_code)]

use std::{
    fs::{File, OpenOptions},
    os::{fd::AsRawFd, raw::c_int},
    ptr,
};

use libloading::Library;
use openremote_media::Size;

use super::profile::VaProfile;
use crate::error::LinuxError;

#[path = "../../generated/va.rs"]
mod sys;

const LIBVA: &str = "libva.so.2";
const LIBVA_DRM: &str = "libva-drm.so.2";

pub(crate) struct Display {
    api: sys::VaApi,
    handle: sys::VADisplay,
    _node: File,
    _drm: Library,
}

impl Display {
    pub(crate) fn open(node: &str) -> Result<Self, LinuxError> {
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
        if unsafe { api.vaInitialize(display, &raw mut major, &raw mut minor) } != 0 {
            return Err(LinuxError::Unavailable("an initialised VA-API display"));
        }
        Ok(Self {
            api,
            handle: display,
            _node: file,
            _drm: drm,
        })
    }

    pub(crate) fn decode_extent(&self, wanted: VaProfile) -> Option<(Size, Size)> {
        if !self.profiles().contains(&wanted.profile) || !self.decodes(wanted.profile) {
            return None;
        }
        let mut attribute = sys::VAConfigAttrib {
            type_: sys::VAConfigAttribType_VAConfigAttribRTFormat,
            value: 0,
        };
        let read = unsafe {
            self.api.vaGetConfigAttributes(
                self.handle,
                wanted.profile,
                sys::VAEntrypoint_VAEntrypointVLD,
                &raw mut attribute,
                1,
            )
        };
        if read != 0
            || attribute.value == sys::VA_ATTRIB_NOT_SUPPORTED
            || attribute.value & wanted.render_target == 0
        {
            return None;
        }
        let mut list = [sys::VAConfigAttrib {
            type_: sys::VAConfigAttribType_VAConfigAttribRTFormat,
            value: wanted.render_target,
        }];
        let mut config = sys::VA_INVALID_ID;
        let created = unsafe {
            self.api.vaCreateConfig(
                self.handle,
                wanted.profile,
                sys::VAEntrypoint_VAEntrypointVLD,
                list.as_mut_ptr(),
                1,
                &raw mut config,
            )
        };
        if created != 0 {
            return None;
        }
        let extent = self.surface_extent(config);
        unsafe { self.api.vaDestroyConfig(self.handle, config) };
        extent
    }

    fn profiles(&self) -> Vec<sys::VAProfile> {
        let capacity = unsafe { self.api.vaMaxNumProfiles(self.handle) };
        let mut list = vec![0; usize::try_from(capacity).unwrap_or(0)];
        let mut found = 0;
        let status = unsafe {
            self.api
                .vaQueryConfigProfiles(self.handle, list.as_mut_ptr(), &raw mut found)
        };
        list.truncate(if status == 0 {
            usize::try_from(found).unwrap_or(0)
        } else {
            0
        });
        list
    }

    fn decodes(&self, profile: sys::VAProfile) -> bool {
        let capacity = unsafe { self.api.vaMaxNumEntrypoints(self.handle) };
        let mut list = vec![0; usize::try_from(capacity).unwrap_or(0)];
        let mut found = 0;
        let status = unsafe {
            self.api
                .vaQueryConfigEntrypoints(self.handle, profile, list.as_mut_ptr(), &raw mut found)
        };
        list.truncate(if status == 0 {
            usize::try_from(found).unwrap_or(0)
        } else {
            0
        });
        list.contains(&sys::VAEntrypoint_VAEntrypointVLD)
    }

    fn surface_extent(&self, config: sys::VAConfigID) -> Option<(Size, Size)> {
        let mut count = 0;
        let counted = unsafe {
            self.api
                .vaQuerySurfaceAttributes(self.handle, config, ptr::null_mut(), &raw mut count)
        };
        if counted != 0 {
            return None;
        }
        let mut attributes: Vec<sys::VASurfaceAttrib> =
            (0..count).map(|_| unsafe { std::mem::zeroed() }).collect();
        let listed = unsafe {
            self.api
                .vaQuerySurfaceAttributes(self.handle, config, attributes.as_mut_ptr(), &raw mut count)
        };
        if listed != 0 {
            return None;
        }
        attributes.truncate(usize::try_from(count).unwrap_or(0));
        let value = |kind: sys::VASurfaceAttribType| {
            attributes
                .iter()
                .find(|attribute| attribute.type_ == kind)
                .and_then(|attribute| u32::try_from(unsafe { attribute.value.value.i }).ok())
        };
        let min = Size::new(
            value(sys::VASurfaceAttribType_VASurfaceAttribMinWidth).unwrap_or(1),
            value(sys::VASurfaceAttribType_VASurfaceAttribMinHeight).unwrap_or(1),
        );
        let max = Size::new(
            value(sys::VASurfaceAttribType_VASurfaceAttribMaxWidth)?,
            value(sys::VASurfaceAttribType_VASurfaceAttribMaxHeight)?,
        );
        Some((min, max))
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        unsafe { self.api.vaTerminate(self.handle) };
    }
}
