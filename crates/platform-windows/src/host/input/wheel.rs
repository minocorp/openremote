use openremote_media::ScrollUnit;

const SCALE: i64 = 5;
const SCALED_UNITS_PER_LINE_UNIT: i64 = SCALE;
const SCALED_UNITS_PER_PIXEL: i64 = 18;
const DEFAULT_PER_NOTCH: u32 = 3;
const PAGE_SCROLL: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WheelSettings {
    pub(crate) lines_per_notch: u32,
    pub(crate) chars_per_notch: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WheelDeltas {
    pub(crate) vertical: i32,
    pub(crate) horizontal: i32,
}

#[derive(Debug, Default)]
pub(crate) struct WheelCarry {
    vertical: i64,
    horizontal: i64,
}

impl WheelCarry {
    pub(crate) fn deltas(
        &mut self,
        dx: i32,
        dy: i32,
        unit: ScrollUnit,
        settings: WheelSettings,
    ) -> WheelDeltas {
        WheelDeltas {
            vertical: carried(&mut self.vertical, scaled(dy, unit), settings.lines_per_notch),
            horizontal: -carried(&mut self.horizontal, scaled(dx, unit), settings.chars_per_notch),
        }
    }
}

fn scaled(delta: i32, unit: ScrollUnit) -> i64 {
    let per_unit = match unit {
        ScrollUnit::Line => SCALED_UNITS_PER_LINE_UNIT,
        ScrollUnit::Pixel => SCALED_UNITS_PER_PIXEL,
    };
    i64::from(delta) * per_unit
}

fn carried(carry: &mut i64, scaled: i64, per_notch: u32) -> i32 {
    let per_notch = match per_notch {
        0 => return 0,
        PAGE_SCROLL => DEFAULT_PER_NOTCH,
        lines => lines,
    };
    let divisor = SCALE * i64::from(per_notch);
    let total = *carry + scaled;
    *carry = total % divisor;
    let limit = i64::from(i32::MAX);
    i32::try_from((total / divisor).clamp(-limit, limit)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULTS: WheelSettings = WheelSettings {
        lines_per_notch: 3,
        chars_per_notch: 3,
    };

    fn deltas(vertical: i32, horizontal: i32) -> WheelDeltas {
        WheelDeltas { vertical, horizontal }
    }

    #[test]
    fn line_units_are_hundred_twentieths_of_a_line_and_a_notch_scrolls_the_configured_lines() {
        let cases = [
            ((0, 360), DEFAULTS, deltas(120, 0)),
            ((0, -360), DEFAULTS, deltas(-120, 0)),
            ((0, 120), DEFAULTS, deltas(40, 0)),
            (
                (0, 120),
                WheelSettings {
                    lines_per_notch: 1,
                    chars_per_notch: 3,
                },
                deltas(120, 0),
            ),
            ((360, 0), DEFAULTS, deltas(0, -120)),
            ((-120, 240), DEFAULTS, deltas(80, 40)),
        ];
        for ((dx, dy), settings, expected) in cases {
            let mut carry = WheelCarry::default();
            assert_eq!(
                carry.deltas(dx, dy, ScrollUnit::Line, settings),
                expected,
                "{dx} {dy}"
            );
        }
    }

    #[test]
    fn a_hundred_pixels_scroll_one_default_notch() {
        let mut carry = WheelCarry::default();
        assert_eq!(carry.deltas(0, 100, ScrollUnit::Pixel, DEFAULTS), deltas(120, 0));
        assert_eq!(carry.deltas(-100, 0, ScrollUnit::Pixel, DEFAULTS), deltas(0, 120));
    }

    #[test]
    fn fractions_of_a_wheel_unit_carry_over_to_later_events() {
        let mut carry = WheelCarry::default();
        let vertical: Vec<i32> = (0..5)
            .map(|_| carry.deltas(0, 1, ScrollUnit::Pixel, DEFAULTS).vertical)
            .collect();
        assert_eq!(vertical, [1, 1, 1, 1, 2]);
        assert_eq!(vertical.iter().sum::<i32>(), 6);
    }

    #[test]
    fn carried_fractions_cancel_when_the_direction_reverses() {
        let mut carry = WheelCarry::default();
        assert_eq!(carry.deltas(0, 1, ScrollUnit::Line, DEFAULTS), deltas(0, 0));
        assert_eq!(carry.deltas(0, -1, ScrollUnit::Line, DEFAULTS), deltas(0, 0));
        assert_eq!(carry.deltas(0, 2, ScrollUnit::Line, DEFAULTS), deltas(0, 0));
        assert_eq!(carry.deltas(0, 1, ScrollUnit::Line, DEFAULTS), deltas(1, 0));
    }

    #[test]
    fn page_scrolling_uses_the_default_lines_and_disabled_scrolling_sends_nothing() {
        let page = WheelSettings {
            lines_per_notch: PAGE_SCROLL,
            chars_per_notch: 0,
        };
        let mut carry = WheelCarry::default();
        assert_eq!(carry.deltas(360, 360, ScrollUnit::Line, page), deltas(120, 0));
    }

    #[test]
    fn enormous_deltas_saturate() {
        let one_line = WheelSettings {
            lines_per_notch: 1,
            chars_per_notch: 1,
        };
        let mut carry = WheelCarry::default();
        assert_eq!(
            carry.deltas(i32::MIN, i32::MAX, ScrollUnit::Pixel, one_line),
            deltas(i32::MAX, i32::MAX)
        );
    }
}
