use openremote_media::{DisplayInfo, Point, Size};
use x11rb::{
    protocol::{
        randr::{ConnectionExt as _, ModeFlag, ModeInfo, Output},
        xproto::{AtomEnum, ConnectionExt as _},
    },
    rust_connection::RustConnection,
};

use super::connection::{Window, failed};
use crate::{display_id::display_id, error::LinuxError, pointer::Region};

const DEFAULT_DPI: f64 = 96.0;
const SCALE_STEP: f64 = 0.25;
const MAX_SCALE_MILLI: u32 = 4000;
const RESOURCE_LONGS: u32 = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Monitor {
    pub(super) name: String,
    pub(super) output: Output,
    pub(super) crtc: u32,
    pub(super) region: Region,
    pub(super) mode: u32,
    pub(super) mode_size: Size,
    pub(super) rotation: u16,
    pub(super) refresh_millihz: u32,
    pub(super) primary: bool,
}

impl Monitor {
    pub(super) fn id(&self) -> u32 {
        display_id(&self.name)
    }

    pub(super) fn info(&self, scale_milli: u32) -> DisplayInfo {
        let pixel_size = Size::new(self.region.w, self.region.h);
        DisplayInfo {
            id: self.id(),
            name: self.name.clone(),
            pixel_size,
            logical_size: logical_size(pixel_size, scale_milli),
            scale_milli,
            refresh_millihz: self.refresh_millihz,
            origin: Point {
                x: self.region.x,
                y: self.region.y,
            },
            is_primary: self.primary,
            is_virtual: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ModeChoice {
    pub(super) id: u32,
    pub(super) size: Size,
    pub(super) refresh_millihz: u32,
}

pub(super) fn logical_size(pixel_size: Size, scale_milli: u32) -> Size {
    let scale = u64::from(scale_milli.max(1));
    let logical = |pixels: u32| u32::try_from(u64::from(pixels) * 1000 / scale).unwrap_or(u32::MAX);
    Size::new(logical(pixel_size.w), logical(pixel_size.h))
}

pub(super) fn refresh_millihz(mode: &ModeInfo) -> u32 {
    let flags = u32::from(mode.mode_flags);
    let lines_per_frame = if flags & u32::from(ModeFlag::DOUBLE_SCAN) != 0 {
        u64::from(mode.vtotal) * 2
    } else {
        u64::from(mode.vtotal)
    };
    let fields_per_frame = if flags & u32::from(ModeFlag::INTERLACE) != 0 {
        2
    } else {
        1
    };
    let pixels_per_frame = u64::from(mode.htotal) * lines_per_frame;
    if pixels_per_frame == 0 {
        return 0;
    }
    let millihz =
        (u64::from(mode.dot_clock) * 1000 * fields_per_frame + pixels_per_frame / 2) / pixels_per_frame;
    u32::try_from(millihz).unwrap_or(u32::MAX)
}

pub(super) fn mode_choice(mode: &ModeInfo) -> ModeChoice {
    ModeChoice {
        id: mode.id,
        size: Size::new(u32::from(mode.width), u32::from(mode.height)),
        refresh_millihz: refresh_millihz(mode),
    }
}

pub(super) fn closest_mode(modes: &[ModeChoice], size: Size, refresh_millihz: u32) -> Option<ModeChoice> {
    modes.iter().copied().min_by_key(|mode| {
        (
            u64::from(mode.size.w.abs_diff(size.w)) + u64::from(mode.size.h.abs_diff(size.h)),
            mode.refresh_millihz.abs_diff(refresh_millihz),
        )
    })
}

pub(super) fn scale_milli_from_resources(resources: &str) -> u32 {
    let dpi = resources
        .lines()
        .find_map(|line| line.strip_prefix("Xft.dpi:"))
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|dpi| dpi.is_finite() && *dpi > 0.0)
        .unwrap_or(DEFAULT_DPI);
    let stepped = (dpi / DEFAULT_DPI / SCALE_STEP).round() * SCALE_STEP;
    scaled_to_milli(stepped)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn scaled_to_milli(scale: f64) -> u32 {
    ((scale * 1000.0).round() as u32).clamp(1000, MAX_SCALE_MILLI)
}

pub(super) fn one_per_crtc(monitors: Vec<Monitor>) -> Vec<Monitor> {
    let mut seen = Vec::new();
    monitors
        .into_iter()
        .filter(|monitor| {
            let first = !seen.contains(&monitor.crtc);
            seen.push(monitor.crtc);
            first
        })
        .collect()
}

pub(super) fn with_primary(mut monitors: Vec<Monitor>, primary: Output) -> Vec<Monitor> {
    let chosen = monitors
        .iter()
        .position(|monitor| monitor.output == primary)
        .or_else(|| (!monitors.is_empty()).then_some(0));
    for (index, monitor) in monitors.iter_mut().enumerate() {
        monitor.primary = Some(index) == chosen;
    }
    monitors
}

pub(super) fn list(conn: &RustConnection, root: Window) -> Result<Vec<Monitor>, LinuxError> {
    let what = "listing the monitors";
    let resources = conn
        .randr_get_screen_resources_current(root)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    let primary = conn
        .randr_get_output_primary(root)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?
        .output;
    let outputs = resources
        .outputs
        .iter()
        .map(|&output| conn.randr_get_output_info(output, resources.config_timestamp))
        .collect::<Result<Vec<_>, _>>()
        .map_err(failed(what))?;
    let mut monitors = Vec::new();
    for (&output, info) in resources.outputs.iter().zip(outputs) {
        let info = info.reply().map_err(failed(what))?;
        if info.crtc == 0 {
            continue;
        }
        let crtc = conn
            .randr_get_crtc_info(info.crtc, resources.config_timestamp)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?;
        let Some(mode) = resources.modes.iter().find(|mode| mode.id == crtc.mode) else {
            continue;
        };
        monitors.push(Monitor {
            name: String::from_utf8_lossy(&info.name).into_owned(),
            output,
            crtc: info.crtc,
            region: Region {
                x: i32::from(crtc.x),
                y: i32::from(crtc.y),
                w: u32::from(crtc.width),
                h: u32::from(crtc.height),
            },
            mode: mode.id,
            mode_size: Size::new(u32::from(mode.width), u32::from(mode.height)),
            rotation: u16::from(crtc.rotation),
            refresh_millihz: refresh_millihz(mode),
            primary: false,
        });
    }
    Ok(with_primary(one_per_crtc(monitors), primary))
}

pub(super) fn find(conn: &RustConnection, root: Window, display: u32) -> Result<Option<Monitor>, LinuxError> {
    Ok(list(conn, root)?
        .into_iter()
        .find(|monitor| monitor.id() == display))
}

pub(super) fn scale_milli(conn: &RustConnection, root: Window) -> u32 {
    let resources = conn
        .get_property(
            false,
            root,
            AtomEnum::RESOURCE_MANAGER,
            AtomEnum::STRING,
            0,
            RESOURCE_LONGS,
        )
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map_or_else(String::new, |reply| {
            String::from_utf8_lossy(&reply.value).into_owned()
        });
    scale_milli_from_resources(&resources)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(dot_clock: u32, htotal: u16, vtotal: u16, flags: ModeFlag) -> ModeInfo {
        ModeInfo {
            id: 1,
            width: 1920,
            height: 1080,
            dot_clock,
            hsync_start: 0,
            hsync_end: 0,
            htotal,
            hskew: 0,
            vsync_start: 0,
            vsync_end: 0,
            vtotal,
            name_len: 0,
            mode_flags: flags,
        }
    }

    fn monitor(name: &str, output: Output, crtc: u32) -> Monitor {
        Monitor {
            name: name.to_owned(),
            output,
            crtc,
            region: Region::default(),
            mode: 1,
            mode_size: Size::new(1920, 1080),
            rotation: 1,
            refresh_millihz: 60_000,
            primary: false,
        }
    }

    #[test]
    fn a_1080p_timing_gives_sixty_hertz_in_millihertz() {
        let mode = timing(148_500_000, 2200, 1125, ModeFlag::from(0u8));
        assert_eq!(refresh_millihz(&mode), 60_000);
    }

    #[test]
    fn interlaced_and_double_scan_timings_change_the_frame_rate() {
        let interlaced = timing(74_250_000, 2200, 1125, ModeFlag::INTERLACE);
        assert_eq!(refresh_millihz(&interlaced), 60_000);
        let doubled = timing(148_500_000, 1650, 750, ModeFlag::DOUBLE_SCAN);
        assert_eq!(refresh_millihz(&doubled), 60_000);
    }

    #[test]
    fn a_timing_without_pixels_has_no_refresh_rate() {
        assert_eq!(refresh_millihz(&timing(1, 0, 0, ModeFlag::from(0u8))), 0);
    }

    #[test]
    fn the_scale_follows_xft_dpi_in_quarter_steps() {
        let cases = [
            ("", 1000),
            ("Xft.dpi:\t96\n", 1000),
            ("Xcursor.size: 24\nXft.dpi:\t192\n", 2000),
            ("Xft.dpi: 120", 1250),
            ("Xft.dpi: 100", 1000),
            ("Xft.dpi: 144", 1500),
            ("Xft.dpi: 48", 1000),
            ("Xft.dpi: nonsense", 1000),
            ("Xft.dpi: 9000", 4000),
        ];
        for (resources, expected) in cases {
            assert_eq!(scale_milli_from_resources(resources), expected, "{resources:?}");
        }
    }

    #[test]
    fn logical_sizes_divide_by_the_scale() {
        assert_eq!(logical_size(Size::new(3840, 2160), 2000), Size::new(1920, 1080));
        assert_eq!(logical_size(Size::new(2560, 1440), 1250), Size::new(2048, 1152));
        assert_eq!(logical_size(Size::new(10, 10), 0), Size::new(10_000, 10_000));
    }

    fn choice(id: u32, w: u32, h: u32, refresh_millihz: u32) -> ModeChoice {
        ModeChoice {
            id,
            size: Size::new(w, h),
            refresh_millihz,
        }
    }

    #[test]
    fn the_closest_mode_prefers_the_size_and_then_the_refresh_rate() {
        let modes = [
            choice(1, 1920, 1080, 60_000),
            choice(2, 1920, 1080, 144_000),
            choice(3, 1280, 720, 60_000),
            choice(4, 2560, 1440, 60_000),
        ];
        let pick = |w, h, refresh| closest_mode(&modes, Size::new(w, h), refresh).map(|mode| mode.id);
        assert_eq!(pick(1920, 1080, 60_000), Some(1));
        assert_eq!(pick(1920, 1080, 120_000), Some(2));
        assert_eq!(pick(1300, 700, 60_000), Some(3));
        assert_eq!(pick(3000, 2000, 60_000), Some(4));
        assert_eq!(closest_mode(&[], Size::new(1, 1), 1), None);
    }

    #[test]
    fn mirrored_outputs_make_one_display() {
        let monitors = vec![monitor("A", 1, 10), monitor("B", 2, 10), monitor("C", 3, 11)];
        let names: Vec<_> = one_per_crtc(monitors)
            .into_iter()
            .map(|monitor| monitor.name)
            .collect();
        assert_eq!(names, ["A", "C"]);
    }

    #[test]
    fn exactly_one_monitor_is_primary() {
        let monitors = vec![monitor("A", 1, 10), monitor("B", 2, 11)];
        let primaries =
            |monitors: Vec<Monitor>| monitors.iter().map(|monitor| monitor.primary).collect::<Vec<_>>();
        assert_eq!(primaries(with_primary(monitors.clone(), 2)), [false, true]);
        assert_eq!(primaries(with_primary(monitors.clone(), 0)), [true, false]);
        assert_eq!(primaries(with_primary(Vec::new(), 0)), Vec::<bool>::new());
    }

    #[test]
    fn display_info_uses_the_connector_name_for_the_id() {
        let mut monitor = monitor("HDMI-1", 1, 10);
        monitor.region = Region {
            x: 1920,
            y: 0,
            w: 3840,
            h: 2160,
        };
        let info = monitor.info(2000);
        assert_eq!(info.id, display_id("HDMI-1"));
        assert_eq!(info.logical_size, Size::new(1920, 1080));
        assert_eq!(info.origin, Point { x: 1920, y: 0 });
        assert!(!info.is_virtual);
    }
}
