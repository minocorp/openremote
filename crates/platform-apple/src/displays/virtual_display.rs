use std::ffi::CStr;

use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::{
    msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_core_foundation::{CGPoint, CGSize};
use objc2_core_graphics::CGDirectDisplayID;
use objc2_foundation::{NSArray, NSString};
use openremote_media::{DisplayMode, Size};

use crate::{
    displays::virtual_mode::{self, VirtualMode},
    error::AppleError,
};

pub(crate) const VENDOR: u32 = 0x4f52;
const PRODUCT: u32 = 0x0001;
const NAME: &str = "OpenRemote";
const RED: CGPoint = CGPoint { x: 0.64, y: 0.33 };
const GREEN: CGPoint = CGPoint { x: 0.30, y: 0.60 };
const BLUE: CGPoint = CGPoint { x: 0.15, y: 0.06 };
const WHITE: CGPoint = CGPoint { x: 0.3127, y: 0.3290 };
pub(crate) struct VirtualDisplay {
    display: Retained<AnyObject>,
    pub(crate) native: CGDirectDisplayID,
    pub(crate) serial: u32,
    pub(crate) max: Size,
}

unsafe impl Send for VirtualDisplay {}

impl VirtualDisplay {
    pub(crate) fn create(mode: DisplayMode, serial: u32) -> Result<Self, AppleError> {
        let max = virtual_mode::max_pixels(mode);
        let descriptor = descriptor(mode, max, serial)?;
        let allocated: Allocated<AnyObject> = unsafe { msg_send![class(c"CGVirtualDisplay")?, alloc] };
        let display: Option<Retained<AnyObject>> =
            unsafe { msg_send![allocated, initWithDescriptor: &*descriptor] };
        let display = display.ok_or(AppleError::Unavailable("virtual display"))?;
        let native: CGDirectDisplayID = unsafe { msg_send![&*display, displayID] };
        if native == 0 {
            return Err(AppleError::Unavailable("virtual display"));
        }
        let created = Self {
            display,
            native,
            serial,
            max,
        };
        created.apply(mode)?;
        Ok(created)
    }

    pub(crate) fn apply(&self, mode: DisplayMode) -> Result<(), AppleError> {
        let settings = settings(virtual_mode::virtual_mode(mode))?;
        let applied: bool = unsafe { msg_send![&*self.display, applySettings: &*settings] };
        if applied {
            Ok(())
        } else {
            Err(AppleError::Unavailable("virtual display mode"))
        }
    }
}

fn descriptor(mode: DisplayMode, max: Size, serial: u32) -> Result<Retained<AnyObject>, AppleError> {
    let descriptor: Retained<AnyObject> = unsafe { msg_send![class(c"CGVirtualDisplayDescriptor")?, new] };
    let queue = DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(
        DispatchQoS::UserInteractive,
    ));
    let (width_mm, height_mm) = virtual_mode::physical_millimeters(mode);
    let millimeters = CGSize {
        width: width_mm,
        height: height_mm,
    };
    unsafe {
        let () = msg_send![&*descriptor, setQueue: &*queue];
        let () = msg_send![&*descriptor, setName: &*NSString::from_str(NAME)];
        let () = msg_send![&*descriptor, setMaxPixelsWide: max.w];
        let () = msg_send![&*descriptor, setMaxPixelsHigh: max.h];
        let () = msg_send![&*descriptor, setSizeInMillimeters: millimeters];
        let () = msg_send![&*descriptor, setSerialNum: serial];
        let () = msg_send![&*descriptor, setProductID: PRODUCT];
        let () = msg_send![&*descriptor, setVendorID: VENDOR];
        let () = msg_send![&*descriptor, setRedPrimary: RED];
        let () = msg_send![&*descriptor, setGreenPrimary: GREEN];
        let () = msg_send![&*descriptor, setBluePrimary: BLUE];
        let () = msg_send![&*descriptor, setWhitePoint: WHITE];
    }
    Ok(descriptor)
}

fn settings(mode: VirtualMode) -> Result<Retained<AnyObject>, AppleError> {
    let allocated: Allocated<AnyObject> = unsafe { msg_send![class(c"CGVirtualDisplayMode")?, alloc] };
    let display_mode: Option<Retained<AnyObject>> = unsafe {
        msg_send![allocated, initWithWidth: mode.width, height: mode.height, refreshRate: mode.refresh_hz]
    };
    let display_mode = display_mode.ok_or(AppleError::Unavailable("virtual display mode"))?;
    let settings: Retained<AnyObject> = unsafe { msg_send![class(c"CGVirtualDisplaySettings")?, new] };
    let modes = NSArray::from_retained_slice(&[display_mode]);
    unsafe {
        let () = msg_send![&*settings, setModes: &*modes];
        let () = msg_send![&*settings, setHiDPI: u32::from(mode.hidpi)];
    }
    Ok(settings)
}

fn class(name: &CStr) -> Result<&'static AnyClass, AppleError> {
    AnyClass::get(name).ok_or(AppleError::Unavailable("CGVirtualDisplay"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_private_virtual_display_classes_are_present() {
        for name in [
            c"CGVirtualDisplay",
            c"CGVirtualDisplayDescriptor",
            c"CGVirtualDisplaySettings",
            c"CGVirtualDisplayMode",
        ] {
            assert!(class(name).is_ok(), "{name:?}");
        }
    }
}
