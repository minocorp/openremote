const BASE_DPI: i64 = 96;
const MARGIN: i32 = 8;
const PADDING: i32 = 12;
const GAP: i32 = 8;
const DOT: i32 = 8;
const INSET: i32 = 4;
const BUTTON_PADDING: i32 = 12;
const MIN_HEIGHT: i32 = 32;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Bounds {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

impl Bounds {
    pub(crate) const fn right(self) -> i32 {
        self.x + self.w
    }

    pub(crate) const fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub(crate) const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Extent {
    pub(crate) w: i32,
    pub(crate) h: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IndicatorLayout {
    pub(crate) window: Bounds,
    pub(crate) dot: Bounds,
    pub(crate) label: Bounds,
    pub(crate) button: Bounds,
}

impl IndicatorLayout {
    pub(crate) fn new(work: Bounds, dpi: u32, label: Extent, end: Extent) -> Self {
        let px = |value| scale(value, dpi);
        let height = px(MIN_HEIGHT)
            .max(label.h + px(PADDING))
            .max(end.h + 2 * px(INSET) + px(GAP));
        let button = Extent {
            w: end.w + 2 * px(BUTTON_PADDING),
            h: height - 2 * px(INSET),
        };
        let fixed = px(PADDING) + px(DOT) + 2 * px(GAP) + button.w + px(INSET);
        let room = (work.w - 2 * px(MARGIN) - fixed).max(0);
        let label_w = label.w.clamp(0, room);
        let width = fixed + label_w;
        let window = Bounds {
            x: work.x + (work.w - width) / 2,
            y: work.y + px(MARGIN),
            w: width,
            h: height,
        };
        let dot = Bounds {
            x: px(PADDING),
            y: (height - px(DOT)) / 2,
            w: px(DOT),
            h: px(DOT),
        };
        let label = Bounds {
            x: dot.right() + px(GAP),
            y: 0,
            w: label_w,
            h: height,
        };
        let button = Bounds {
            x: label.right() + px(GAP),
            y: px(INSET),
            w: button.w,
            h: button.h,
        };
        Self {
            window,
            dot,
            label,
            button,
        }
    }
}

pub(crate) fn scale(value: i32, dpi: u32) -> i32 {
    let scaled = (i64::from(value) * i64::from(dpi) + BASE_DPI / 2) / BASE_DPI;
    i32::try_from(scaled).unwrap_or(i32::MAX)
}

pub(crate) fn point_from_lparam(lparam: isize) -> (i32, i32) {
    let [x_low, x_high, y_low, y_high, ..] = lparam.to_le_bytes();
    (
        i32::from(i16::from_le_bytes([x_low, x_high])),
        i32::from(i16::from_le_bytes([y_low, y_high])),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Bounds = Bounds {
        x: 0,
        y: 0,
        w: 1920,
        h: 1040,
    };
    const LABEL: Extent = Extent { w: 200, h: 16 };
    const END: Extent = Extent { w: 40, h: 16 };

    #[test]
    fn the_pill_sits_centred_just_below_the_top_of_the_work_area() {
        let layout = IndicatorLayout::new(WORK, 96, LABEL, END);
        assert_eq!(
            layout.window,
            Bounds {
                x: 808,
                y: 8,
                w: 304,
                h: 32
            }
        );
        assert_eq!(
            layout.dot,
            Bounds {
                x: 12,
                y: 12,
                w: 8,
                h: 8
            }
        );
        assert_eq!(
            layout.label,
            Bounds {
                x: 28,
                y: 0,
                w: 200,
                h: 32
            }
        );
        assert_eq!(
            layout.button,
            Bounds {
                x: 236,
                y: 4,
                w: 64,
                h: 24
            }
        );
        assert_eq!(layout.button.right() + 4, layout.window.w);
    }

    #[test]
    fn a_work_area_moved_by_a_taskbar_moves_the_pill_with_it() {
        let work = Bounds {
            x: -1920,
            y: 48,
            w: 1920,
            h: 1032,
        };
        let window = IndicatorLayout::new(work, 96, LABEL, END).window;
        assert_eq!((window.x, window.y), (-1112, 56));
    }

    #[test]
    fn everything_but_the_measured_text_grows_with_the_monitor_scale() {
        let layout = IndicatorLayout::new(WORK, 144, Extent { w: 300, h: 24 }, Extent { w: 60, h: 24 });
        assert_eq!(layout.window.h, 48);
        assert_eq!(layout.window.y, 12);
        assert_eq!(
            layout.dot,
            Bounds {
                x: 18,
                y: 18,
                w: 12,
                h: 12
            }
        );
        assert_eq!(
            layout.button,
            Bounds {
                x: 354,
                y: 6,
                w: 96,
                h: 36
            }
        );
        assert_eq!(layout.window.w, 456);
    }

    #[test]
    fn tall_text_makes_the_pill_taller() {
        let layout = IndicatorLayout::new(WORK, 96, Extent { w: 100, h: 30 }, Extent { w: 40, h: 30 });
        assert_eq!(layout.window.h, 46);
        assert_eq!(layout.button.h, 38);
    }

    #[test]
    fn a_long_label_is_shortened_so_the_pill_stays_on_screen() {
        let narrow = Bounds {
            x: 100,
            y: 0,
            w: 400,
            h: 300,
        };
        let layout = IndicatorLayout::new(narrow, 96, Extent { w: 5000, h: 16 }, END);
        assert_eq!(layout.window.w, 400 - 2 * 8);
        assert_eq!(layout.window.x, 108);
        assert_eq!(layout.label.w, 400 - 2 * 8 - 104);
    }

    #[test]
    fn only_presses_inside_the_button_count_as_disconnect() {
        let button = IndicatorLayout::new(WORK, 96, LABEL, END).button;
        let cases = [
            ((236, 4), true),
            ((299, 27), true),
            ((260, 16), true),
            ((235, 16), false),
            ((300, 16), false),
            ((260, 3), false),
            ((260, 28), false),
            ((100, 16), false),
        ];
        for ((x, y), inside) in cases {
            assert_eq!(button.contains(x, y), inside, "{x},{y}");
        }
    }

    #[test]
    fn scaling_rounds_to_the_nearest_pixel() {
        let cases = [
            (8, 96, 8),
            (8, 120, 10),
            (12, 120, 15),
            (5, 144, 8),
            (32, 192, 64),
            (1, 72, 1),
        ];
        for (value, dpi, scaled) in cases {
            assert_eq!(scale(value, dpi), scaled, "{value} at {dpi}");
        }
    }

    #[test]
    fn mouse_positions_unpack_from_lparam_including_negative_ones() {
        let pack = |x: i16, y: i16| -> isize {
            let [x_low, x_high] = x.to_le_bytes();
            let [y_low, y_high] = y.to_le_bytes();
            isize::from_le_bytes({
                let mut bytes = [0; size_of::<isize>()];
                bytes[..4].copy_from_slice(&[x_low, x_high, y_low, y_high]);
                bytes
            })
        };
        for (x, y) in [(0, 0), (10, 20), (-5, 7), (300, -1), (i16::MAX, i16::MIN)] {
            assert_eq!(point_from_lparam(pack(x, y)), (i32::from(x), i32::from(y)));
        }
    }
}
