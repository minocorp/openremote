use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint},
    UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
};

use crate::{error::WindowsError, host::system::layout::Bounds};

const DEFAULT_DPI: u32 = 96;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PrimaryMonitor {
    pub(super) work: Bounds,
    pub(super) dpi: u32,
}

pub(super) fn primary_monitor() -> Result<PrimaryMonitor, WindowsError> {
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or_default(),
        ..MONITORINFO::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
        return Err(WindowsError::Unavailable("the primary monitor"));
    }
    let mut dpi_x = DEFAULT_DPI;
    let mut dpi_y = DEFAULT_DPI;
    let dpi = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) }
        .map_or(DEFAULT_DPI, |()| dpi_x);
    let work = info.rcWork;
    Ok(PrimaryMonitor {
        work: Bounds {
            x: work.left,
            y: work.top,
            w: work.right - work.left,
            h: work.bottom - work.top,
        },
        dpi,
    })
}
