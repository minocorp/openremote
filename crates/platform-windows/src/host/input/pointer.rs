use openremote_media::PointerAt;

const NORMALIZED_MAX: i64 = 65535;
const VIRTUAL_DESK_SPAN: i64 = 65536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScreenRect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeskPoint {
    pub(crate) dx: i32,
    pub(crate) dy: i32,
}

pub(crate) fn desk_point(at: PointerAt, display: ScreenRect, desk: ScreenRect) -> DeskPoint {
    DeskPoint {
        dx: desk_coordinate(display.x + display_pixel(at.x, display.w), desk.x, desk.w),
        dy: desk_coordinate(display.y + display_pixel(at.y, display.h), desk.y, desk.h),
    }
}

fn display_pixel(normalized: u16, extent: i32) -> i32 {
    let last = i64::from(extent.max(1) - 1);
    let pixel = (i64::from(normalized) * last + NORMALIZED_MAX / 2) / NORMALIZED_MAX;
    i32::try_from(pixel).unwrap_or_default()
}

fn desk_coordinate(pixel: i32, origin: i32, extent: i32) -> i32 {
    let extent = i64::from(extent.max(1));
    let offset = i64::from(pixel) - i64::from(origin);
    let centre = (2 * offset + 1) * VIRTUAL_DESK_SPAN / (2 * extent);
    i32::try_from(centre.clamp(0, NORMALIZED_MAX)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARY: ScreenRect = ScreenRect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };

    fn truncating_pixel(coordinate: i32, origin: i32, extent: i32) -> i32 {
        origin + i32::try_from(i64::from(coordinate) * i64::from(extent) / VIRTUAL_DESK_SPAN).unwrap()
    }

    fn corner_to_corner_pixel(coordinate: i32, origin: i32, extent: i32) -> i32 {
        let last = i64::from(extent - 1);
        origin + i32::try_from((i64::from(coordinate) * last + NORMALIZED_MAX / 2) / NORMALIZED_MAX).unwrap()
    }

    #[test]
    fn every_pixel_maps_to_a_coordinate_that_lands_on_it_under_either_windows_rounding() {
        for (origin, extent) in [(0, 1), (0, 3), (0, 1366), (-1920, 5760), (0, 7680), (-300, 2561)] {
            for pixel in origin..origin + extent {
                let coordinate = desk_coordinate(pixel, origin, extent);
                assert!((0..=65535).contains(&coordinate));
                assert_eq!(
                    truncating_pixel(coordinate, origin, extent),
                    pixel,
                    "{origin} {extent}"
                );
                assert_eq!(
                    corner_to_corner_pixel(coordinate, origin, extent),
                    pixel,
                    "{origin} {extent}"
                );
            }
        }
    }

    #[test]
    fn normalized_display_positions_reach_the_first_middle_and_last_pixel() {
        let cases = [(0, 0), (32768, 960), (65535, 1919)];
        for (normalized, pixel) in cases {
            assert_eq!(display_pixel(normalized, 1920), pixel, "{normalized}");
        }
        assert_eq!(display_pixel(65535, 1), 0);
        assert_eq!(display_pixel(65535, 0), 0);
    }

    #[test]
    fn a_pointer_on_a_display_left_of_the_primary_lands_in_the_left_part_of_the_desk() {
        let left = ScreenRect {
            x: -2560,
            y: -360,
            w: 2560,
            h: 1440,
        };
        let desk = ScreenRect {
            x: -2560,
            y: -360,
            w: 4480,
            h: 1440,
        };
        let at = |x, y| PointerAt { display: 2, x, y };
        let top_left = desk_point(at(0, 0), left, desk);
        assert_eq!(truncating_pixel(top_left.dx, desk.x, desk.w), -2560);
        assert_eq!(truncating_pixel(top_left.dy, desk.y, desk.h), -360);
        let bottom_right = desk_point(at(65535, 65535), left, desk);
        assert_eq!(truncating_pixel(bottom_right.dx, desk.x, desk.w), -1);
        assert_eq!(truncating_pixel(bottom_right.dy, desk.y, desk.h), 1079);
        let primary_origin = desk_point(at(0, 0), PRIMARY, desk);
        assert_eq!(truncating_pixel(primary_origin.dx, desk.x, desk.w), 0);
        assert_eq!(truncating_pixel(primary_origin.dy, desk.y, desk.h), 0);
    }

    #[test]
    fn pixels_outside_the_desk_are_clamped_to_its_edges() {
        assert_eq!(desk_coordinate(-5, 0, 1920), 0);
        assert_eq!(desk_coordinate(4000, 0, 1920), 65535);
    }
}
