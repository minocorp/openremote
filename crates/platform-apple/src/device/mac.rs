use std::{ffi::c_void, ptr};

use objc2_core_foundation::CFString;
use openremote_media::{DisplayBackend, DisplayInfo};
use openremote_proto::wire;

use crate::{cf, displays::MacDisplays};

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCopyComputerName(store: *const c_void, encoding: *mut u32) -> *mut CFString;
}

pub fn device_name() -> Option<String> {
    let name = unsafe { SCDynamicStoreCopyComputerName(ptr::null(), ptr::null_mut()) };
    cf::take_created(name)
        .map(|name| name.to_string())
        .filter(|name| !name.is_empty())
}

pub const fn device_os() -> wire::Os {
    wire::Os::Macos
}

pub fn main_screen() -> wire::Screen {
    MacDisplays::new()
        .displays()
        .iter()
        .find(|display| display.is_primary)
        .map_or_default(screen)
}

fn screen(display: &DisplayInfo) -> wire::Screen {
    wire::Screen {
        logical_size: Some(display.logical_size.into()),
        scale_milli: display.scale_milli,
        refresh_millihz: display.refresh_millihz,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_mac_has_a_computer_name() {
        assert!(device_name().is_some_and(|name| !name.trim().is_empty()));
    }

    #[test]
    fn the_main_screen_has_a_size_a_scale_and_a_refresh_rate() {
        let screen = main_screen();
        let size = screen.logical_size.unwrap_or_default();
        assert!(size.width > 0 && size.height > 0);
        assert!(screen.scale_milli >= 1000);
        assert!(screen.refresh_millihz > 0);
    }
}
