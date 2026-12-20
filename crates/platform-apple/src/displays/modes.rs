use openremote_media::{DisplayMode, Size};

const DEFAULT_REFRESH_MILLIHZ: u32 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ModeChoice {
    pub(crate) pixel: Size,
    pub(crate) points: Size,
    pub(crate) refresh_millihz: u32,
    pub(crate) usable: bool,
}

impl ModeChoice {
    fn covers(self, wanted: Size) -> bool {
        wanted.fits_within(self.pixel)
    }
}

pub(crate) fn nearest(modes: &[ModeChoice], wanted: DisplayMode) -> Option<usize> {
    modes
        .iter()
        .enumerate()
        .filter(|(_, mode)| mode.usable)
        .min_by_key(|(_, mode)| {
            (
                !mode.covers(wanted.pixel_size),
                mode.pixel.w.abs_diff(wanted.pixel_size.w) + mode.pixel.h.abs_diff(wanted.pixel_size.h),
                scale_milli(mode.pixel, mode.points).abs_diff(wanted.scale_milli),
                mode.refresh_millihz.abs_diff(wanted.refresh_millihz),
            )
        })
        .map(|(index, _)| index)
}

pub(crate) fn scale_milli(pixel: Size, points: Size) -> u32 {
    if points.w == 0 {
        return 1000;
    }
    u32::try_from(u64::from(pixel.w) * 1000 / u64::from(points.w)).unwrap_or(u32::MAX)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn refresh_millihz(hertz: f64) -> u32 {
    let millihertz = (hertz * 1000.0).round();
    if millihertz.is_finite() && millihertz >= 1.0 {
        millihertz.min(f64::from(u32::MAX)) as u32
    } else {
        DEFAULT_REFRESH_MILLIHZ
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(pixel: (u32, u32), points: (u32, u32), refresh_hz: u32) -> ModeChoice {
        ModeChoice {
            pixel: Size::new(pixel.0, pixel.1),
            points: Size::new(points.0, points.1),
            refresh_millihz: refresh_hz * 1000,
            usable: true,
        }
    }

    fn wanted(pixel: (u32, u32), scale_milli: u32, refresh_hz: u32) -> DisplayMode {
        DisplayMode {
            pixel_size: Size::new(pixel.0, pixel.1),
            scale_milli,
            refresh_millihz: refresh_hz * 1000,
        }
    }

    fn external_4k() -> Vec<ModeChoice> {
        vec![
            mode((3840, 2160), (3840, 2160), 60),
            mode((3840, 2160), (1920, 1080), 60),
            mode((5120, 2880), (2560, 1440), 60),
            mode((2560, 1440), (2560, 1440), 60),
            mode((1920, 1080), (1920, 1080), 60),
            mode((1920, 1080), (1920, 1080), 30),
        ]
    }

    #[test]
    fn an_exact_match_wins() {
        assert_eq!(nearest(&external_4k(), wanted((2560, 1440), 1000, 60)), Some(3));
    }

    #[test]
    fn a_mode_at_least_as_large_as_the_window_beats_a_closer_smaller_one() {
        assert_eq!(nearest(&external_4k(), wanted((2500, 1400), 1000, 60)), Some(3));
        assert_eq!(nearest(&external_4k(), wanted((2600, 1460), 1000, 60)), Some(0));
    }

    #[test]
    fn among_equal_pixel_sizes_the_closer_scale_wins() {
        assert_eq!(nearest(&external_4k(), wanted((3840, 2160), 2000, 60)), Some(1));
        assert_eq!(nearest(&external_4k(), wanted((3840, 2160), 1000, 60)), Some(0));
    }

    #[test]
    fn among_equal_sizes_and_scales_the_closer_refresh_rate_wins() {
        assert_eq!(nearest(&external_4k(), wanted((1920, 1080), 1000, 30)), Some(5));
        assert_eq!(nearest(&external_4k(), wanted((1920, 1080), 1000, 120)), Some(4));
    }

    #[test]
    fn a_window_larger_than_every_mode_gets_the_largest() {
        assert_eq!(nearest(&external_4k(), wanted((7000, 4000), 2000, 60)), Some(2));
    }

    #[test]
    fn scale_is_pixels_per_point_in_thousandths() {
        assert_eq!(scale_milli(Size::new(3024, 1964), Size::new(1512, 982)), 2000);
        assert_eq!(scale_milli(Size::new(1920, 1080), Size::new(1920, 1080)), 1000);
        assert_eq!(scale_milli(Size::new(3840, 2160), Size::new(2560, 1440)), 1500);
        assert_eq!(scale_milli(Size::new(1, 1), Size::new(0, 0)), 1000);
    }

    #[test]
    fn displays_without_a_refresh_rate_count_as_sixty_hertz() {
        assert_eq!(refresh_millihz(0.0), 60_000);
        assert_eq!(refresh_millihz(f64::NAN), 60_000);
        assert_eq!(refresh_millihz(59.94), 59_940);
        assert_eq!(refresh_millihz(120.0), 120_000);
    }

    #[test]
    fn modes_unusable_for_the_desktop_are_never_chosen() {
        let mut modes = external_4k();
        modes[3].usable = false;
        assert_eq!(nearest(&modes, wanted((2560, 1440), 1000, 60)), Some(0));
        assert_eq!(nearest(&[], wanted((2560, 1440), 1000, 60)), None);
    }
}
