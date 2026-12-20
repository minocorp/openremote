use openremote_media::{CursorPosition, CursorShape};

const NORMALIZED_MAX: f64 = 65535.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Region {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

impl Region {
    pub(crate) fn point(self, x: u16, y: u16) -> (f64, f64) {
        (
            f64::from(self.x) + spread(x, self.w),
            f64::from(self.y) + spread(y, self.h),
        )
    }

    pub(crate) fn pixel(self, x: u16, y: u16) -> (i32, i32) {
        let (x, y) = self.point(x, y);
        (rounded(x), rounded(y))
    }

    pub(crate) fn contains(self, x: f64, y: f64) -> bool {
        let (left, top) = (f64::from(self.x), f64::from(self.y));
        x >= left && y >= top && x < left + f64::from(self.w) && y < top + f64::from(self.h)
    }

    pub(crate) fn cursor(self, display: u32, x: f64, y: f64) -> CursorPosition {
        CursorPosition {
            display,
            x: normalized(x - f64::from(self.x), self.w),
            y: normalized(y - f64::from(self.y), self.h),
            visible: self.contains(x, y),
        }
    }
}

fn spread(value: u16, extent: u32) -> f64 {
    f64::from(value) / NORMALIZED_MAX * f64::from(extent.saturating_sub(1))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn normalized(offset: f64, extent: u32) -> u16 {
    if extent <= 1 || offset.is_nan() {
        return 0;
    }
    (offset / f64::from(extent - 1) * NORMALIZED_MAX)
        .round()
        .clamp(0.0, NORMALIZED_MAX) as u16
}

#[allow(clippy::cast_possible_truncation)]
fn rounded(value: f64) -> i32 {
    value.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

#[derive(Debug, Default)]
pub(crate) struct CursorTracker {
    shape: Option<u64>,
    position: Option<CursorPosition>,
}

impl CursorTracker {
    pub(crate) fn new_shape(&mut self, shape: &CursorShape) -> bool {
        self.shape.replace(shape.id) != Some(shape.id)
    }

    pub(crate) fn moved(&mut self, position: CursorPosition) -> bool {
        self.position.replace(position) != Some(position)
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{Bytes, Point};

    use super::*;

    const RIGHT: Region = Region {
        x: 1920,
        y: 100,
        w: 2560,
        h: 1440,
    };

    #[test]
    fn normalized_coordinates_span_the_display_corner_to_corner() {
        assert_eq!(RIGHT.pixel(0, 0), (1920, 100));
        assert_eq!(RIGHT.pixel(65535, 65535), (1920 + 2559, 100 + 1439));
        assert_eq!(RIGHT.point(32768, 0).0, 1920.0 + 32768.0 / 65535.0 * 2559.0);
    }

    #[test]
    fn cursor_positions_invert_pointer_coordinates() {
        for (x, y) in [(0, 0), (65535, 65535), (1000, 64000)] {
            let (px, py) = RIGHT.point(x, y);
            assert_eq!(
                RIGHT.cursor(2, px, py),
                CursorPosition {
                    display: 2,
                    x,
                    y,
                    visible: true
                }
            );
        }
    }

    #[test]
    fn a_cursor_outside_the_display_is_hidden_and_clamped() {
        let left_of = RIGHT.cursor(2, 10.0, 50.0);
        assert_eq!((left_of.x, left_of.y, left_of.visible), (0, 0, false));
        let beyond = RIGHT.cursor(2, 9000.0, 9000.0);
        assert_eq!((beyond.x, beyond.y, beyond.visible), (65535, 65535, false));
    }

    #[test]
    fn degenerate_regions_do_not_divide_by_zero() {
        let dot = Region {
            x: 0,
            y: 0,
            w: 1,
            h: 0,
        };
        assert_eq!(dot.cursor(1, 0.0, 0.0).x, 0);
        assert_eq!(dot.pixel(65535, 65535), (0, 0));
    }

    #[test]
    fn the_tracker_reports_shapes_and_positions_only_when_they_change() {
        let mut tracker = CursorTracker::default();
        let shape = |id| CursorShape {
            id,
            png: Bytes::new(),
            hotspot: Point::default(),
            scale_milli: 1000,
        };
        assert!(tracker.new_shape(&shape(1)));
        assert!(!tracker.new_shape(&shape(1)));
        assert!(tracker.new_shape(&shape(2)));
        let at = RIGHT.cursor(2, 2000.0, 200.0);
        assert!(tracker.moved(at));
        assert!(!tracker.moved(at));
        assert!(tracker.moved(CursorPosition { visible: false, ..at }));
    }
}
