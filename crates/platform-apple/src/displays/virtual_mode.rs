use openremote_media::{DisplayMode, Size};

pub(crate) const MAX_PIXELS: Size = Size::new(5120, 2880);
const HIDPI_FROM_SCALE_MILLI: u32 = 1500;
const HIDPI_PIXELS_PER_INCH: f64 = 218.0;
const STANDARD_PIXELS_PER_INCH: f64 = 109.0;
const MILLIMETERS_PER_INCH: f64 = 25.4;
const DEFAULT_REFRESH_HZ: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VirtualMode {
    pub(crate) hidpi: bool,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) refresh_hz: f64,
}

pub(crate) fn virtual_mode(mode: DisplayMode) -> VirtualMode {
    let hidpi = mode.scale_milli >= HIDPI_FROM_SCALE_MILLI;
    let divisor = if hidpi { 2 } else { 1 };
    let refresh_hz = if mode.refresh_millihz == 0 {
        DEFAULT_REFRESH_HZ
    } else {
        f64::from(mode.refresh_millihz) / 1000.0
    };
    VirtualMode {
        hidpi,
        width: (mode.pixel_size.w / divisor).max(1),
        height: (mode.pixel_size.h / divisor).max(1),
        refresh_hz,
    }
}

pub(crate) fn max_pixels(mode: DisplayMode) -> Size {
    Size::new(
        MAX_PIXELS.w.max(mode.pixel_size.w),
        MAX_PIXELS.h.max(mode.pixel_size.h),
    )
}

pub(crate) fn fits(mode: DisplayMode, max: Size) -> bool {
    mode.pixel_size.fits_within(max)
}

pub(crate) fn physical_millimeters(mode: DisplayMode) -> (f64, f64) {
    let pixels_per_inch = if virtual_mode(mode).hidpi {
        HIDPI_PIXELS_PER_INCH
    } else {
        STANDARD_PIXELS_PER_INCH
    };
    let millimeters = |pixels: u32| f64::from(pixels) / pixels_per_inch * MILLIMETERS_PER_INCH;
    (millimeters(mode.pixel_size.w), millimeters(mode.pixel_size.h))
}

pub(crate) fn free_serial(used: impl IntoIterator<Item = u32>) -> u32 {
    let used: Vec<u32> = used.into_iter().collect();
    (1..=u32::MAX).find(|serial| !used.contains(serial)).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(w: u32, h: u32, scale_milli: u32, refresh_millihz: u32) -> DisplayMode {
        DisplayMode {
            pixel_size: Size::new(w, h),
            scale_milli,
            refresh_millihz,
        }
    }

    #[test]
    fn retina_windows_become_hidpi_modes_measured_in_points() {
        assert_eq!(
            virtual_mode(mode(2880, 1800, 2000, 60_000)),
            VirtualMode {
                hidpi: true,
                width: 1440,
                height: 900,
                refresh_hz: 60.0
            }
        );
    }

    #[test]
    fn standard_windows_become_modes_measured_in_pixels() {
        assert_eq!(
            virtual_mode(mode(1920, 1080, 1000, 120_000)),
            VirtualMode {
                hidpi: false,
                width: 1920,
                height: 1080,
                refresh_hz: 120.0
            }
        );
        assert!(!virtual_mode(mode(1920, 1080, 1250, 60_000)).hidpi);
        assert!(virtual_mode(mode(1920, 1080, 1500, 60_000)).hidpi);
    }

    #[test]
    fn an_unknown_refresh_rate_means_sixty_hertz() {
        assert_eq!(virtual_mode(mode(1920, 1080, 1000, 0)).refresh_hz, 60.0);
    }

    #[test]
    fn the_frame_buffer_holds_at_least_5k_so_windows_can_grow() {
        assert_eq!(max_pixels(mode(1280, 800, 1000, 0)), Size::new(5120, 2880));
        assert_eq!(max_pixels(mode(6016, 3384, 2000, 0)), Size::new(6016, 3384));
        assert!(fits(mode(5120, 2880, 2000, 0), MAX_PIXELS));
        assert!(!fits(mode(5122, 2880, 2000, 0), MAX_PIXELS));
    }

    #[test]
    fn the_physical_size_gives_a_plausible_density() {
        let (width, height) = physical_millimeters(mode(2880, 1800, 2000, 0));
        assert!((width - 335.6).abs() < 0.5 && (height - 209.7).abs() < 0.5);
        let (width, _) = physical_millimeters(mode(1920, 1080, 1000, 0));
        assert!((width - 447.4).abs() < 0.5);
    }

    #[test]
    fn serials_reuse_the_lowest_free_number() {
        assert_eq!(free_serial([]), 1);
        assert_eq!(free_serial([1, 2, 4]), 3);
    }
}
