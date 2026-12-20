use std::mem::size_of;

use windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW},
        UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        },
    },
    core::BOOL,
};

use super::pointer::ScreenRect;
use crate::{display_id::display_id, error::WindowsError, win::wide::from_wide};

#[derive(Debug, Clone, Copy)]
struct Monitor {
    id: u32,
    rect: ScreenRect,
}

pub(super) fn display_rect(id: u32) -> Result<ScreenRect, WindowsError> {
    monitors()
        .into_iter()
        .find(|monitor| monitor.id == id)
        .map(|monitor| monitor.rect)
        .ok_or(WindowsError::Unavailable("the display the pointer is on"))
}

pub(super) fn virtual_desk() -> ScreenRect {
    let metric = |index| unsafe { GetSystemMetrics(index) };
    ScreenRect {
        x: metric(SM_XVIRTUALSCREEN),
        y: metric(SM_YVIRTUALSCREEN),
        w: metric(SM_CXVIRTUALSCREEN),
        h: metric(SM_CYVIRTUALSCREEN),
    }
}

fn monitors() -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    let collector = LPARAM((&raw mut found).expose_provenance().cast_signed());
    let _enumerated = unsafe { EnumDisplayMonitors(None, None, Some(collect), collector) };
    found
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, collector: LPARAM) -> BOOL {
    let found = std::ptr::with_exposed_provenance_mut::<Vec<Monitor>>(collector.0.cast_unsigned());
    if let Some(described) = describe(monitor) {
        unsafe { (*found).push(described) };
    }
    true.into()
}

fn describe(monitor: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = u32::try_from(size_of::<MONITORINFOEXW>()).ok()?;
    unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) }
        .ok()
        .ok()?;
    let bounds = info.monitorInfo.rcMonitor;
    Some(Monitor {
        id: display_id(&from_wide(&info.szDevice))?,
        rect: ScreenRect {
            x: bounds.left,
            y: bounds.top,
            w: bounds.right - bounds.left,
            h: bounds.bottom - bounds.top,
        },
    })
}
