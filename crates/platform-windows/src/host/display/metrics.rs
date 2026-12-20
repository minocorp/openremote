use openremote_media::Size;

const BASE_DPI: u32 = 96;
const UNIT_SCALE_MILLI: u32 = 1000;

pub(crate) fn scale_milli(dpi: u32) -> u32 {
    match dpi {
        0 => UNIT_SCALE_MILLI,
        dpi => dpi.saturating_mul(UNIT_SCALE_MILLI) / BASE_DPI,
    }
}

pub(crate) fn logical_size(pixel_size: Size, scale_milli: u32) -> Size {
    Size::new(
        logical_length(pixel_size.w, scale_milli),
        logical_length(pixel_size.h, scale_milli),
    )
}

pub(crate) fn refresh_millihz(numerator: u32, denominator: u32) -> u32 {
    if denominator == 0 {
        return 0;
    }
    let denominator = u64::from(denominator);
    let millihz = (u64::from(numerator) * 1000 + denominator / 2) / denominator;
    u32::try_from(millihz).unwrap_or(u32::MAX)
}

fn logical_length(pixels: u32, scale_milli: u32) -> u32 {
    if scale_milli == 0 {
        return pixels;
    }
    let scale = u64::from(scale_milli);
    let length = (u64::from(pixels) * u64::from(UNIT_SCALE_MILLI) + scale / 2) / scale;
    u32::try_from(length).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_is_the_monitor_dpi_over_ninety_six() {
        let cases = [
            (96, 1000),
            (120, 1250),
            (144, 1500),
            (192, 2000),
            (240, 2500),
            (0, 1000),
        ];
        for (dpi, expected) in cases {
            assert_eq!(scale_milli(dpi), expected, "{dpi} dpi");
        }
    }

    #[test]
    fn the_logical_size_is_the_pixel_size_over_the_scale() {
        let cases = [
            (Size::new(1920, 1080), 1000, Size::new(1920, 1080)),
            (Size::new(3840, 2160), 2000, Size::new(1920, 1080)),
            (Size::new(2560, 1440), 1500, Size::new(1707, 960)),
            (Size::new(2880, 1800), 1750, Size::new(1646, 1029)),
            (Size::new(1920, 1080), 0, Size::new(1920, 1080)),
        ];
        for (pixels, scale, expected) in cases {
            assert_eq!(logical_size(pixels, scale), expected, "{pixels:?} at {scale}");
        }
    }

    #[test]
    fn refresh_rates_become_millihertz_rounded_to_the_nearest() {
        let cases = [
            (60, 1, 60_000),
            (60_000, 1001, 59_940),
            (144_000, 1000, 144_000),
            (119_880, 1000, 119_880),
            (60, 0, 0),
        ];
        for (numerator, denominator, expected) in cases {
            assert_eq!(
                refresh_millihz(numerator, denominator),
                expected,
                "{numerator}/{denominator}"
            );
        }
    }
}
