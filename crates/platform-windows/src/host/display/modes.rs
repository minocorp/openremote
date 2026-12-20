use windows::{
    Win32::Graphics::Gdi::{
        CDS_TYPE, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_BADMODE, DISP_CHANGE_SUCCESSFUL,
        DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW,
    },
    core::PCWSTR,
};

use super::mode_choice::Mode;
use crate::error::WindowsError;

const FOR_THIS_SESSION: CDS_TYPE = CDS_TYPE(0);

pub(crate) fn supported(device: &[u16]) -> Vec<Mode> {
    let mut modes = Vec::new();
    let mut index = 0;
    while let Some(mode) = enumerate(device, index) {
        if !modes.contains(&mode) {
            modes.push(mode);
        }
        index += 1;
    }
    modes
}

pub(crate) fn apply(device: &[u16], mode: Mode) -> Result<(), WindowsError> {
    let settings = DEVMODEW {
        dmSize: devmode_size(),
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY,
        dmPelsWidth: mode.width,
        dmPelsHeight: mode.height,
        dmDisplayFrequency: mode.refresh_millihz / 1000,
        ..Default::default()
    };
    let result = unsafe {
        ChangeDisplaySettingsExW(
            PCWSTR(device.as_ptr()),
            Some(&raw const settings),
            None,
            FOR_THIS_SESSION,
            None,
        )
    };
    match result {
        DISP_CHANGE_SUCCESSFUL => Ok(()),
        DISP_CHANGE_BADMODE => Err(WindowsError::Unsupported("that display mode")),
        other => Err(WindowsError::Os {
            call: "ChangeDisplaySettingsExW",
            code: other.0,
        }),
    }
}

fn enumerate(device: &[u16], index: u32) -> Option<Mode> {
    let mut settings = DEVMODEW {
        dmSize: devmode_size(),
        ..Default::default()
    };
    let found = unsafe {
        EnumDisplaySettingsW(
            PCWSTR(device.as_ptr()),
            ENUM_DISPLAY_SETTINGS_MODE(index),
            &raw mut settings,
        )
    };
    found.as_bool().then_some(Mode {
        width: settings.dmPelsWidth,
        height: settings.dmPelsHeight,
        refresh_millihz: settings.dmDisplayFrequency.saturating_mul(1000),
    })
}

fn devmode_size() -> u16 {
    u16::try_from(size_of::<DEVMODEW>()).unwrap_or(u16::MAX)
}
