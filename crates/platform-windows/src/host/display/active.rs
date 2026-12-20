use openremote_media::{DisplayInfo, Point, Size};
use windows::Win32::Devices::Display::{DISPLAYCONFIG_PATH_INFO, QDC_ALL_PATHS, QDC_ONLY_ACTIVE_PATHS};

use super::{
    adapter::DriverAdapters,
    config::{self, Config},
    dpi::{self, PerMonitorAwareness},
    metrics, records,
};
use crate::{display_id::display_id, error::WindowsError};

pub(crate) fn current() -> Vec<DisplayInfo> {
    displays().unwrap_or_else(|error| {
        tracing::warn!(%error, "could not read the display configuration");
        Vec::new()
    })
}

pub(crate) fn virtual_ids() -> Result<Vec<u32>, WindowsError> {
    Ok(displays()?
        .into_iter()
        .filter(|display| display.is_virtual)
        .map(|display| display.id)
        .collect())
}

pub(crate) fn displays() -> Result<Vec<DisplayInfo>, WindowsError> {
    let config = config::query(QDC_ONLY_ACTIVE_PATHS)?;
    let mut adapters = DriverAdapters::default();
    let _awareness = PerMonitorAwareness::enter();
    let mut displays: Vec<DisplayInfo> = Vec::new();
    for path in &config.paths {
        match describe(&config, path, &mut adapters) {
            Ok(Some(display)) if displays.iter().all(|known| known.id != display.id) => {
                displays.push(display);
            }
            Ok(_) => {}
            Err(error) => tracing::debug!(%error, "skipped a display path"),
        }
    }
    displays.sort_by_key(|display| display.id);
    Ok(displays)
}

pub(crate) fn driver_target_count() -> Result<u32, WindowsError> {
    let config = config::query(QDC_ALL_PATHS)?;
    let mut adapters = DriverAdapters::default();
    let mut targets = Vec::new();
    for path in &config.paths {
        let target = &path.targetInfo;
        let key = (target.adapterId.LowPart, target.adapterId.HighPart, target.id);
        if target.targetAvailable.as_bool() && !targets.contains(&key) && adapters.drives(target.adapterId) {
            targets.push(key);
        }
    }
    Ok(u32::try_from(targets.len()).unwrap_or(u32::MAX))
}

fn describe(
    config: &Config,
    path: &DISPLAYCONFIG_PATH_INFO,
    adapters: &mut DriverAdapters,
) -> Result<Option<DisplayInfo>, WindowsError> {
    let Some(source) = records::source_mode(config, path) else {
        return Ok(None);
    };
    let gdi_name = config::source_gdi_name(path.sourceInfo.adapterId, path.sourceInfo.id)?;
    let Some(id) = display_id(&gdi_name) else {
        return Ok(None);
    };
    let name = config::target_friendly_name(path.targetInfo.adapterId, path.targetInfo.id)
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or(gdi_name);
    let pixel_size = Size::new(source.width, source.height);
    let origin = Point {
        x: source.position.x,
        y: source.position.y,
    };
    let scale_milli = metrics::scale_milli(dpi::dpi_at(origin.x, origin.y).unwrap_or_default());
    let refresh = path.targetInfo.refreshRate;
    Ok(Some(DisplayInfo {
        id,
        name,
        pixel_size,
        logical_size: metrics::logical_size(pixel_size, scale_milli),
        scale_milli,
        refresh_millihz: metrics::refresh_millihz(refresh.Numerator, refresh.Denominator),
        origin,
        is_primary: origin.x == 0 && origin.y == 0,
        is_virtual: adapters.drives(path.targetInfo.adapterId),
    }))
}
