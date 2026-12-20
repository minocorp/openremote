use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint},
    UI::HiDpi::{
        DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
        MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext,
    },
};

#[derive(Debug)]
pub(crate) struct PerMonitorAwareness {
    previous: usize,
}

impl PerMonitorAwareness {
    pub(crate) fn enter() -> Self {
        let previous = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        Self {
            previous: previous.0.expose_provenance(),
        }
    }
}

impl Drop for PerMonitorAwareness {
    fn drop(&mut self) {
        if self.previous != 0 {
            let previous = DPI_AWARENESS_CONTEXT(std::ptr::with_exposed_provenance_mut(self.previous));
            unsafe { SetThreadDpiAwarenessContext(previous) };
        }
    }
}

pub(crate) fn dpi_at(x: i32, y: i32) -> Option<u32> {
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    if monitor.is_invalid() {
        return None;
    }
    let mut horizontal = 0;
    let mut vertical = 0;
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut horizontal, &raw mut vertical) }.ok()?;
    Some(horizontal)
}
