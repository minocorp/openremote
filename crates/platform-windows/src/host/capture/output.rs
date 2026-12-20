use openremote_media::{Point, Size};
use windows::Win32::{
    Graphics::{
        Dxgi::{IDXGIOutput, IDXGIOutput1},
        Gdi::HMONITOR,
    },
    UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
};
use windows_core::Interface;

use crate::{
    display_id::display_id,
    error::{OsContext, WindowsError},
    gpu::{Adapter, factory},
    win::wide::from_wide,
};

const DEFAULT_DPI: u32 = 96;

#[derive(Debug, Clone)]
pub(crate) struct DisplayOutput {
    pub(crate) display: u32,
    pub(crate) adapter: Adapter,
    pub(crate) output: IDXGIOutput1,
    pub(crate) origin: Point,
    pub(crate) size: Size,
    monitor: usize,
}

impl DisplayOutput {
    pub(crate) fn find(display: u32) -> Result<Self, WindowsError> {
        outputs()?
            .into_iter()
            .find(|output| output.display == display)
            .ok_or(WindowsError::Unavailable("the requested display"))
    }

    pub(crate) fn primary() -> Result<Self, WindowsError> {
        outputs()?
            .into_iter()
            .find(|output| output.origin == Point::default())
            .ok_or(WindowsError::Unavailable("the primary display"))
    }

    pub(crate) fn monitor(&self) -> HMONITOR {
        HMONITOR(std::ptr::with_exposed_provenance_mut(self.monitor))
    }

    pub(crate) fn scale_milli(&self) -> u32 {
        let (mut x, mut y) = (DEFAULT_DPI, DEFAULT_DPI);
        if unsafe { GetDpiForMonitor(self.monitor(), MDT_EFFECTIVE_DPI, &raw mut x, &raw mut y) }.is_err() {
            return 1000;
        }
        x * 1000 / DEFAULT_DPI
    }
}

fn outputs() -> Result<Vec<DisplayOutput>, WindowsError> {
    let factory = factory()?;
    let adapters = (0..).map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok());
    Ok(adapters
        .filter_map(|adapter| Adapter::new(adapter).ok())
        .flat_map(|adapter| {
            let outputs: Vec<IDXGIOutput> = (0..)
                .map_while(|index| unsafe { adapter.dxgi.EnumOutputs(index) }.ok())
                .collect();
            outputs
                .into_iter()
                .filter_map(move |output| describe(&adapter, &output).ok().flatten())
        })
        .collect())
}

fn describe(adapter: &Adapter, output: &IDXGIOutput) -> Result<Option<DisplayOutput>, WindowsError> {
    let description = unsafe { output.GetDesc() }.os("IDXGIOutput::GetDesc")?;
    let Some(display) = display_id(&from_wide(&description.DeviceName)) else {
        return Ok(None);
    };
    if !description.AttachedToDesktop.as_bool() {
        return Ok(None);
    }
    let bounds = description.DesktopCoordinates;
    let width = u32::try_from(bounds.right - bounds.left).unwrap_or(0);
    let height = u32::try_from(bounds.bottom - bounds.top).unwrap_or(0);
    Ok(Some(DisplayOutput {
        display,
        adapter: adapter.clone(),
        output: output.cast().os("IDXGIOutput1")?,
        origin: Point {
            x: bounds.left,
            y: bounds.top,
        },
        size: Size::new(width, height),
        monitor: description.Monitor.0.expose_provenance(),
    }))
}
