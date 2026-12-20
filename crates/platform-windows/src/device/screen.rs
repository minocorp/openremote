use openremote_media::Size;

const BASE_DPI: u32 = 96;
const MILLI: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimaryScreen {
    pub logical_size: Size,
    pub scale_milli: u32,
    pub refresh_millihz: u32,
}

impl PrimaryScreen {
    pub(crate) fn from_monitor(pixels: Size, dpi: u32, refresh_hz: u32) -> Self {
        let dpi = if dpi == 0 { BASE_DPI } else { dpi };
        Self {
            logical_size: Size::new(logical(pixels.w, dpi), logical(pixels.h, dpi)),
            scale_milli: rounded_ratio(dpi, MILLI, BASE_DPI),
            refresh_millihz: known_refresh(refresh_hz) * MILLI,
        }
    }
}

fn logical(pixels: u32, dpi: u32) -> u32 {
    rounded_ratio(pixels, BASE_DPI, dpi)
}

fn rounded_ratio(value: u32, numerator: u32, denominator: u32) -> u32 {
    let scaled =
        (u64::from(value) * u64::from(numerator) + u64::from(denominator) / 2) / u64::from(denominator);
    u32::try_from(scaled).unwrap_or(u32::MAX)
}

fn known_refresh(hz: u32) -> u32 {
    if hz <= 1 { 0 } else { hz }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_effective_dpi_sets_the_scale_and_the_logical_size() {
        let cases = [
            (Size::new(1920, 1080), 96, Size::new(1920, 1080), 1000),
            (Size::new(2560, 1600), 120, Size::new(2048, 1280), 1250),
            (Size::new(3840, 2160), 144, Size::new(2560, 1440), 1500),
            (Size::new(3840, 2400), 192, Size::new(1920, 1200), 2000),
            (Size::new(1366, 768), 120, Size::new(1093, 614), 1250),
        ];
        for (pixels, dpi, logical, scale_milli) in cases {
            let screen = PrimaryScreen::from_monitor(pixels, dpi, 60);
            assert_eq!(screen.logical_size, logical, "{pixels:?} at {dpi} dpi");
            assert_eq!(screen.scale_milli, scale_milli, "{pixels:?} at {dpi} dpi");
        }
    }

    #[test]
    fn a_missing_dpi_counts_as_the_base_dpi() {
        let screen = PrimaryScreen::from_monitor(Size::new(1920, 1080), 0, 60);

        assert_eq!(screen.logical_size, Size::new(1920, 1080));
        assert_eq!(screen.scale_milli, 1000);
    }

    #[test]
    fn the_refresh_rate_is_in_millihertz_and_the_hardware_default_markers_are_unknown() {
        let cases = [(60, 60_000), (144, 144_000), (59, 59_000), (1, 0), (0, 0)];
        for (hz, millihz) in cases {
            let screen = PrimaryScreen::from_monitor(Size::new(1920, 1080), 96, hz);
            assert_eq!(screen.refresh_millihz, millihz, "{hz} Hz");
        }
    }
}
