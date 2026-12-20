use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{
    CGEventType, CGMomentumScrollPhase, CGMouseButton, CGScrollEventUnit, CGScrollPhase,
};
use openremote_media::{MouseButton, ScrollPhase, ScrollUnit};

use crate::pointer::Bounds;

const NORMALIZED_MAX: f64 = 65535.0;
const CLICK_SLOP_POINTS: f64 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    Down,
    Up,
    Dragged,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Move {
    pub(crate) kind: CGEventType,
    pub(crate) button: CGMouseButton,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Press {
    pub(crate) kind: CGEventType,
    pub(crate) button: CGMouseButton,
    pub(crate) clicks: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScrollFields {
    pub(crate) unit: CGScrollEventUnit,
    pub(crate) continuous: bool,
    pub(crate) phase: CGScrollPhase,
    pub(crate) momentum: CGMomentumScrollPhase,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Click {
    button: MouseButton,
    at_us: u64,
    point: CGPoint,
}

#[derive(Debug, Default)]
pub(crate) struct Mouse {
    held: Vec<MouseButton>,
    at: Option<CGPoint>,
    last_click: Option<Click>,
    clicks: i64,
}

impl Mouse {
    pub(crate) fn move_to(&mut self, point: CGPoint) -> Option<Move> {
        if self.at == Some(point) {
            return None;
        }
        self.at = Some(point);
        Some(match self.held.first() {
            Some(&button) => Move {
                kind: event_type(button, Motion::Dragged),
                button: button_number(button),
            },
            None => Move {
                kind: CGEventType::MouseMoved,
                button: CGMouseButton::Left,
            },
        })
    }

    pub(crate) fn press(
        &mut self,
        button: MouseButton,
        down: bool,
        point: CGPoint,
        now_us: u64,
        double_click_us: u64,
    ) -> Option<Press> {
        let held = self.held.contains(&button);
        if down == held {
            return None;
        }
        if down {
            self.held.push(button);
            self.clicks = match self.last_click {
                Some(last)
                    if last.button == button
                        && now_us.saturating_sub(last.at_us) <= double_click_us
                        && distance(last.point, point) <= CLICK_SLOP_POINTS =>
                {
                    self.clicks + 1
                }
                _ => 1,
            };
            self.last_click = Some(Click {
                button,
                at_us: now_us,
                point,
            });
        } else {
            self.held.retain(|&other| other != button);
        }
        let clicks = if self.last_click.is_some_and(|last| last.button == button) {
            self.clicks
        } else {
            1
        };
        Some(Press {
            kind: event_type(button, if down { Motion::Down } else { Motion::Up }),
            button: button_number(button),
            clicks,
        })
    }

    pub(crate) fn position(&self) -> Option<CGPoint> {
        self.at
    }

    pub(crate) fn release_all(&mut self) -> Vec<MouseButton> {
        let mut held = std::mem::take(&mut self.held);
        held.reverse();
        held
    }
}

pub(crate) fn global_point(x: u16, y: u16, bounds: Bounds) -> CGPoint {
    CGPoint {
        x: bounds.x + f64::from(x) / NORMALIZED_MAX * (bounds.w - 1.0).max(0.0),
        y: bounds.y + f64::from(y) / NORMALIZED_MAX * (bounds.h - 1.0).max(0.0),
    }
}

pub(crate) const fn button_number(button: MouseButton) -> CGMouseButton {
    CGMouseButton(match button {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
    })
}

pub(crate) const fn event_type(button: MouseButton, motion: Motion) -> CGEventType {
    match (button, motion) {
        (MouseButton::Left, Motion::Down) => CGEventType::LeftMouseDown,
        (MouseButton::Left, Motion::Up) => CGEventType::LeftMouseUp,
        (MouseButton::Left, Motion::Dragged) => CGEventType::LeftMouseDragged,
        (MouseButton::Right, Motion::Down) => CGEventType::RightMouseDown,
        (MouseButton::Right, Motion::Up) => CGEventType::RightMouseUp,
        (MouseButton::Right, Motion::Dragged) => CGEventType::RightMouseDragged,
        (_, Motion::Down) => CGEventType::OtherMouseDown,
        (_, Motion::Up) => CGEventType::OtherMouseUp,
        (_, Motion::Dragged) => CGEventType::OtherMouseDragged,
    }
}

pub(crate) fn scroll_fields(unit: ScrollUnit, phase: ScrollPhase) -> ScrollFields {
    let (phase, momentum) = match phase {
        ScrollPhase::None => (CGScrollPhase(0), CGMomentumScrollPhase::None),
        ScrollPhase::Began => (CGScrollPhase::Began, CGMomentumScrollPhase::None),
        ScrollPhase::Changed => (CGScrollPhase::Changed, CGMomentumScrollPhase::None),
        ScrollPhase::Ended => (CGScrollPhase::Ended, CGMomentumScrollPhase::None),
        ScrollPhase::MomentumBegan => (CGScrollPhase(0), CGMomentumScrollPhase::Begin),
        ScrollPhase::MomentumChanged => (CGScrollPhase(0), CGMomentumScrollPhase::Continue),
        ScrollPhase::MomentumEnded => (CGScrollPhase(0), CGMomentumScrollPhase::End),
    };
    let (unit, continuous) = match unit {
        ScrollUnit::Pixel => (CGScrollEventUnit::Pixel, true),
        ScrollUnit::Line => (CGScrollEventUnit::Line, false),
    };
    ScrollFields {
        unit,
        continuous,
        phase,
        momentum,
    }
}

fn distance(a: CGPoint, b: CGPoint) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointer;

    const DISPLAY: Bounds = Bounds {
        x: -1920.0,
        y: 100.0,
        w: 1920.0,
        h: 1080.0,
    };
    const DOUBLE_CLICK_US: u64 = 500_000;

    fn point(x: f64, y: f64) -> CGPoint {
        CGPoint { x, y }
    }

    #[test]
    fn normalized_corners_land_on_the_display_edges() {
        assert_eq!(global_point(0, 0, DISPLAY), point(-1920.0, 100.0));
        assert_eq!(global_point(65535, 65535, DISPLAY), point(-1.0, 1179.0));
    }

    #[test]
    fn mapping_inverts_the_cursor_position_normalization() {
        for (x, y) in [(0.0, 0.0), (959.0, 539.0), (1919.0, 1079.0), (123.0, 1000.0)] {
            let global = point(DISPLAY.x + x, DISPLAY.y + y);
            let normalized = pointer::position(2, global.x, global.y, DISPLAY);
            let back = global_point(normalized.x, normalized.y, DISPLAY);
            assert!(
                (back.x - global.x).abs() < 0.05 && (back.y - global.y).abs() < 0.05,
                "{x},{y}"
            );
        }
    }

    #[test]
    fn every_button_has_its_own_number_and_event_types() {
        let cases = [
            (
                MouseButton::Left,
                0,
                CGEventType::LeftMouseDown,
                CGEventType::LeftMouseUp,
            ),
            (
                MouseButton::Right,
                1,
                CGEventType::RightMouseDown,
                CGEventType::RightMouseUp,
            ),
            (
                MouseButton::Middle,
                2,
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
            ),
            (
                MouseButton::Back,
                3,
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
            ),
            (
                MouseButton::Forward,
                4,
                CGEventType::OtherMouseDown,
                CGEventType::OtherMouseUp,
            ),
        ];
        for (button, number, down, up) in cases {
            assert_eq!(button_number(button), CGMouseButton(number));
            assert_eq!(event_type(button, Motion::Down), down);
            assert_eq!(event_type(button, Motion::Up), up);
        }
    }

    #[test]
    fn moving_to_the_same_point_twice_sends_one_move() {
        let mut mouse = Mouse::default();
        assert!(mouse.move_to(point(1.0, 1.0)).is_some());
        assert_eq!(mouse.move_to(point(1.0, 1.0)), None);
    }

    #[test]
    fn moving_with_a_button_held_drags_that_button() {
        let mut mouse = Mouse::default();
        mouse.press(MouseButton::Right, true, point(0.0, 0.0), 0, DOUBLE_CLICK_US);
        assert_eq!(
            mouse.move_to(point(5.0, 5.0)),
            Some(Move {
                kind: CGEventType::RightMouseDragged,
                button: CGMouseButton::Right
            })
        );
        mouse.press(MouseButton::Right, false, point(5.0, 5.0), 0, DOUBLE_CLICK_US);
        assert_eq!(
            mouse.move_to(point(6.0, 5.0)).unwrap().kind,
            CGEventType::MouseMoved
        );
    }

    #[test]
    fn quick_presses_at_the_same_place_count_up_as_multi_clicks() {
        let mut mouse = Mouse::default();
        let mut click = |at_us, x| {
            let down = mouse
                .press(MouseButton::Left, true, point(x, 0.0), at_us, DOUBLE_CLICK_US)
                .unwrap();
            let up = mouse
                .press(
                    MouseButton::Left,
                    false,
                    point(x, 0.0),
                    at_us + 50_000,
                    DOUBLE_CLICK_US,
                )
                .unwrap();
            assert_eq!(down.clicks, up.clicks);
            down.clicks
        };
        assert_eq!(click(0, 10.0), 1);
        assert_eq!(click(200_000, 11.0), 2);
        assert_eq!(click(400_000, 12.0), 3);
        assert_eq!(click(1_500_000, 12.0), 1);
        assert_eq!(click(1_600_000, 40.0), 1);
    }

    #[test]
    fn a_press_of_another_button_starts_a_new_click_count() {
        let mut mouse = Mouse::default();
        mouse.press(MouseButton::Left, true, point(0.0, 0.0), 0, DOUBLE_CLICK_US);
        mouse.press(MouseButton::Left, false, point(0.0, 0.0), 10, DOUBLE_CLICK_US);
        let right = mouse
            .press(MouseButton::Right, true, point(0.0, 0.0), 20, DOUBLE_CLICK_US)
            .unwrap();
        assert_eq!(right.clicks, 1);
    }

    #[test]
    fn duplicate_downs_and_stray_ups_are_dropped() {
        let mut mouse = Mouse::default();
        assert_eq!(
            mouse.press(MouseButton::Left, false, point(0.0, 0.0), 0, DOUBLE_CLICK_US),
            None
        );
        assert!(
            mouse
                .press(MouseButton::Left, true, point(0.0, 0.0), 0, DOUBLE_CLICK_US)
                .is_some()
        );
        assert_eq!(
            mouse.press(MouseButton::Left, true, point(0.0, 0.0), 0, DOUBLE_CLICK_US),
            None
        );
    }

    #[test]
    fn release_all_returns_held_buttons_newest_first_and_forgets_them() {
        let mut mouse = Mouse::default();
        mouse.press(MouseButton::Left, true, point(0.0, 0.0), 0, DOUBLE_CLICK_US);
        mouse.press(MouseButton::Back, true, point(0.0, 0.0), 0, DOUBLE_CLICK_US);
        assert_eq!(mouse.release_all(), [MouseButton::Back, MouseButton::Left]);
        assert_eq!(mouse.release_all(), []);
    }

    #[test]
    fn scroll_phases_map_to_gesture_and_momentum_fields() {
        let cases = [
            (ScrollPhase::None, 0, 0),
            (ScrollPhase::Began, 1, 0),
            (ScrollPhase::Changed, 2, 0),
            (ScrollPhase::Ended, 4, 0),
            (ScrollPhase::MomentumBegan, 0, 1),
            (ScrollPhase::MomentumChanged, 0, 2),
            (ScrollPhase::MomentumEnded, 0, 3),
        ];
        for (phase, gesture, momentum) in cases {
            let fields = scroll_fields(ScrollUnit::Pixel, phase);
            assert_eq!(
                (fields.phase.0, fields.momentum.0),
                (gesture, momentum),
                "{phase:?}"
            );
        }
    }

    #[test]
    fn pixel_scrolls_are_continuous_and_line_scrolls_are_not() {
        let pixel = scroll_fields(ScrollUnit::Pixel, ScrollPhase::Changed);
        assert_eq!((pixel.unit, pixel.continuous), (CGScrollEventUnit::Pixel, true));
        let line = scroll_fields(ScrollUnit::Line, ScrollPhase::None);
        assert_eq!((line.unit, line.continuous), (CGScrollEventUnit::Line, false));
    }
}
