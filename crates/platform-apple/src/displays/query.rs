use std::ptr;

use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject},
};
use objc2_core_foundation::{CFArray, CFRetained};
use objc2_core_graphics::{
    CGBeginDisplayConfiguration, CGCancelDisplayConfiguration, CGCompleteDisplayConfiguration,
    CGConfigureOption, CGDirectDisplayID, CGDisplayBounds, CGDisplayConfigRef, CGDisplayCopyAllDisplayModes,
    CGDisplayCopyDisplayMode, CGDisplayIsMain, CGDisplayMirrorsDisplay, CGDisplayMode, CGDisplayModelNumber,
    CGDisplaySerialNumber, CGDisplayVendorNumber, CGError, kCGDisplayShowDuplicateLowResolutionModes,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, ns_string};
use openremote_media::{DisplayInfo, Point, Size};

use crate::{
    cf, display_ids,
    displays::{
        arrangement::{Identity, ModeKey},
        modes::{self, ModeChoice},
        virtual_display,
    },
    error::AppleError,
};

pub(crate) struct Mode {
    pub(crate) handle: CFRetained<CGDisplayMode>,
    pub(crate) choice: ModeChoice,
    pub(crate) key: ModeKey,
}

pub(crate) fn current_displays() -> Vec<DisplayInfo> {
    let names = screen_names();
    display_ids::online_displays()
        .into_iter()
        .filter(|&native| CGDisplayMirrorsDisplay(native) == 0)
        .filter_map(|native| describe(native, &names))
        .collect()
}

pub(crate) fn identity(native: CGDirectDisplayID) -> Identity {
    Identity {
        native,
        vendor: CGDisplayVendorNumber(native),
        model: CGDisplayModelNumber(native),
        serial: CGDisplaySerialNumber(native),
    }
}

pub(crate) fn current_mode(native: CGDirectDisplayID) -> Option<Mode> {
    CGDisplayCopyDisplayMode(native).map(read_mode)
}

pub(crate) fn all_modes(native: CGDirectDisplayID) -> Vec<Mode> {
    let options = cf::dictionary(&[(
        unsafe { kCGDisplayShowDuplicateLowResolutionModes },
        cf::boolean(true),
    )]);
    let Some(modes) = (unsafe { CGDisplayCopyAllDisplayModes(native, Some(options.as_opaque())) }) else {
        return Vec::new();
    };
    let modes: CFRetained<CFArray<CGDisplayMode>> = unsafe { CFRetained::cast_unchecked(modes) };
    modes.to_vec().into_iter().map(read_mode).collect()
}

pub(crate) fn origin(native: CGDirectDisplayID) -> (i32, i32) {
    let bounds = CGDisplayBounds(native);
    (whole(bounds.origin.x), whole(bounds.origin.y))
}

pub(crate) fn configure(
    change: impl FnOnce(CGDisplayConfigRef) -> Result<(), AppleError>,
) -> Result<(), AppleError> {
    let mut config: CGDisplayConfigRef = ptr::null_mut();
    status("CGBeginDisplayConfiguration", unsafe {
        CGBeginDisplayConfiguration(&raw mut config)
    })?;
    match change(config) {
        Ok(()) => status("CGCompleteDisplayConfiguration", unsafe {
            CGCompleteDisplayConfiguration(config, CGConfigureOption::ForSession)
        }),
        Err(error) => {
            unsafe { CGCancelDisplayConfiguration(config) };
            Err(error)
        }
    }
}

pub(crate) fn status(call: &'static str, error: CGError) -> Result<(), AppleError> {
    AppleError::check(call, error.0)
}

fn describe(native: CGDirectDisplayID, names: &[(CGDirectDisplayID, String)]) -> Option<DisplayInfo> {
    let id = display_ids::wire_id(native)?;
    let mode = current_mode(native)?;
    let (x, y) = origin(native);
    let name = names
        .iter()
        .find(|(screen, _)| *screen == native)
        .map_or_else(|| format!("Display {id}"), |(_, name)| name.clone());
    Some(DisplayInfo {
        id,
        name,
        pixel_size: mode.choice.pixel,
        logical_size: mode.choice.points,
        scale_milli: modes::scale_milli(mode.choice.pixel, mode.choice.points),
        refresh_millihz: mode.choice.refresh_millihz,
        origin: Point { x, y },
        is_primary: CGDisplayIsMain(native),
        is_virtual: CGDisplayVendorNumber(native) == virtual_display::VENDOR,
    })
}

fn read_mode(handle: CFRetained<CGDisplayMode>) -> Mode {
    let mode = Some(&*handle);
    let pixel = Size::new(
        dimension(CGDisplayMode::pixel_width(mode)),
        dimension(CGDisplayMode::pixel_height(mode)),
    );
    let points = Size::new(
        dimension(CGDisplayMode::width(mode)),
        dimension(CGDisplayMode::height(mode)),
    );
    let refresh_millihz = modes::refresh_millihz(CGDisplayMode::refresh_rate(mode));
    let usable = CGDisplayMode::is_usable_for_desktop_gui(mode);
    let io_mode = CGDisplayMode::io_display_mode_id(mode);
    Mode {
        choice: ModeChoice {
            pixel,
            points,
            refresh_millihz,
            usable,
        },
        key: ModeKey {
            pixel: (pixel.w, pixel.h),
            points: (points.w, points.h),
            refresh_millihz,
            io_mode,
        },
        handle,
    }
}

fn screen_names() -> Vec<(CGDirectDisplayID, String)> {
    let Some(class) = AnyClass::get(c"NSScreen") else {
        return Vec::new();
    };
    let screens: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![class, screens] };
    screens
        .iter()
        .flat_map(|screens| screens.iter())
        .filter_map(|screen| {
            let description: Option<Retained<NSDictionary<NSString, AnyObject>>> =
                unsafe { msg_send![&*screen, deviceDescription] };
            let number = description?
                .objectForKey(ns_string!("NSScreenNumber"))?
                .downcast::<NSNumber>()
                .ok()?;
            let name: Option<Retained<NSString>> = unsafe { msg_send![&*screen, localizedName] };
            Some((number.unsignedIntValue(), name?.to_string()))
        })
        .collect()
}

fn dimension(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[allow(clippy::cast_possible_truncation)]
fn whole(value: f64) -> i32 {
    value.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}
