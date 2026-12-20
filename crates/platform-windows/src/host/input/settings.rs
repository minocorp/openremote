use std::ffi::c_void;

use openremote_media::RepeatPolicy;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETKEYBOARDDELAY, SPI_GETKEYBOARDSPEED, SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES,
    SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

use super::{repeat::repeat_policy, wheel::WheelSettings};

const DEFAULT_DELAY_SETTING: u32 = 1;
const DEFAULT_SPEED_SETTING: u32 = 31;
const DEFAULT_PER_NOTCH: u32 = 3;

pub(super) fn keyboard_repeat() -> RepeatPolicy {
    repeat_policy(
        read(SPI_GETKEYBOARDDELAY).unwrap_or(DEFAULT_DELAY_SETTING),
        read(SPI_GETKEYBOARDSPEED).unwrap_or(DEFAULT_SPEED_SETTING),
    )
}

pub(super) fn wheel() -> WheelSettings {
    WheelSettings {
        lines_per_notch: read(SPI_GETWHEELSCROLLLINES).unwrap_or(DEFAULT_PER_NOTCH),
        chars_per_notch: read(SPI_GETWHEELSCROLLCHARS).unwrap_or(DEFAULT_PER_NOTCH),
    }
}

fn read(action: SYSTEM_PARAMETERS_INFO_ACTION) -> Option<u32> {
    let mut value = 0_u32;
    unsafe {
        SystemParametersInfoW(
            action,
            0,
            Some((&raw mut value).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    Some(value)
}
