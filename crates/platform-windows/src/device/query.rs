use openremote_media::Size;
use windows::Win32::{
    Foundation::POINT,
    Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME},
    Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY,
        MONITORINFO, MONITORINFOEXW, MonitorFromPoint,
    },
    System::SystemInformation::{ComputerNamePhysicalDnsHostname, GetComputerNameExW},
    UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
};
use windows_core::{PCWSTR, PWSTR};

use super::{languages::split_multi_string, screen::PrimaryScreen};
use crate::error::{OsContext, WindowsError};

pub fn device_name() -> Result<String, WindowsError> {
    let mut length = 0;
    let _ = unsafe { GetComputerNameExW(ComputerNamePhysicalDnsHostname, None, &raw mut length) };
    let mut buffer = vec![0_u16; units(length)];
    unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            Some(PWSTR(buffer.as_mut_ptr())),
            &raw mut length,
        )
    }
    .os("GetComputerNameExW")?;
    buffer.truncate(units(length));
    String::from_utf16(&buffer).map_err(|_| WindowsError::Unavailable("the computer name"))
}

pub fn preferred_languages() -> Result<Vec<String>, WindowsError> {
    let mut count = 0;
    let mut length = 0;
    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &raw mut count, None, &raw mut length) }
        .os("GetUserPreferredUILanguages")?;
    let mut buffer = vec![0_u16; units(length)];
    unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &raw mut count,
            Some(PWSTR(buffer.as_mut_ptr())),
            &raw mut length,
        )
    }
    .os("GetUserPreferredUILanguages")?;
    Ok(split_multi_string(&buffer))
}

pub fn primary_screen() -> Result<PrimaryScreen, WindowsError> {
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFOEXW>()).unwrap_or_default(),
            ..MONITORINFO::default()
        },
        ..MONITORINFOEXW::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) }.as_bool() {
        return Err(WindowsError::Unavailable("the primary monitor"));
    }
    let mut dpi_x = 0;
    let mut dpi_y = 0;
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) }
        .os("GetDpiForMonitor")?;
    let bounds = info.monitorInfo.rcMonitor;
    let pixels = Size::new(
        (bounds.right - bounds.left).unsigned_abs(),
        (bounds.bottom - bounds.top).unsigned_abs(),
    );
    Ok(PrimaryScreen::from_monitor(
        pixels,
        dpi_x,
        refresh_hz(&info.szDevice),
    ))
}

fn refresh_hz(device: &[u16; 32]) -> u32 {
    let mut mode = DEVMODEW {
        dmSize: u16::try_from(size_of::<DEVMODEW>()).unwrap_or_default(),
        ..DEVMODEW::default()
    };
    let found =
        unsafe { EnumDisplaySettingsW(PCWSTR(device.as_ptr()), ENUM_CURRENT_SETTINGS, &raw mut mode) };
    if found.as_bool() {
        mode.dmDisplayFrequency
    } else {
        0
    }
}

fn units(length: u32) -> usize {
    usize::try_from(length).unwrap_or_default()
}
