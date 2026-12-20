use openremote_media::ScrollUnit;

pub(crate) const PIXELS_PER_LINE: i32 = 15;
pub(crate) const V120_PER_LINE: i32 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Lines {
    pub(crate) right: i32,
    pub(crate) down: i32,
}

#[derive(Debug, Default)]
pub(crate) struct LineAccumulator {
    pixels_right: i32,
    pixels_down: i32,
}

impl LineAccumulator {
    pub(crate) fn lines(&mut self, dx: i32, dy: i32, unit: ScrollUnit) -> Lines {
        match unit {
            ScrollUnit::Line => Lines { right: dx, down: dy },
            ScrollUnit::Pixel => {
                self.pixels_right = self.pixels_right.saturating_add(dx);
                self.pixels_down = self.pixels_down.saturating_add(dy);
                Lines {
                    right: take_lines(&mut self.pixels_right),
                    down: take_lines(&mut self.pixels_down),
                }
            }
        }
    }
}

fn take_lines(pixels: &mut i32) -> i32 {
    let lines = *pixels / PIXELS_PER_LINE;
    *pixels -= lines * PIXELS_PER_LINE;
    lines
}

pub(crate) fn smooth_pixels(delta: i32, unit: ScrollUnit) -> f64 {
    match unit {
        ScrollUnit::Line => f64::from(delta.saturating_mul(PIXELS_PER_LINE)),
        ScrollUnit::Pixel => f64::from(delta),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_deltas_pass_through() {
        let mut accumulator = LineAccumulator::default();
        assert_eq!(
            accumulator.lines(-2, 3, ScrollUnit::Line),
            Lines { right: -2, down: 3 }
        );
    }

    #[test]
    fn pixel_deltas_accumulate_into_whole_lines_in_both_directions() {
        let mut accumulator = LineAccumulator::default();
        assert_eq!(accumulator.lines(0, 10, ScrollUnit::Pixel), Lines::default());
        assert_eq!(
            accumulator.lines(0, 10, ScrollUnit::Pixel),
            Lines { right: 0, down: 1 }
        );
        assert_eq!(
            accumulator.lines(-31, -5, ScrollUnit::Pixel),
            Lines { right: -2, down: 0 }
        );
        assert_eq!(
            accumulator.lines(1, 0, ScrollUnit::Pixel),
            Lines { right: 0, down: 0 }
        );
        assert_eq!(
            accumulator.lines(0, -15, ScrollUnit::Pixel),
            Lines { right: 0, down: -1 }
        );
    }

    #[test]
    fn smooth_deltas_are_in_pixels() {
        assert_eq!(smooth_pixels(2, ScrollUnit::Line), 30.0);
        assert_eq!(smooth_pixels(-7, ScrollUnit::Pixel), -7.0);
    }
}
