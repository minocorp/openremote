use openremote_media::{HostInput, PointerAt, ScrollPhase, ScrollUnit};

use crate::keys::{evdev_button, evdev_key};
use crate::scroll::{V120_PER_LINE, smooth_pixels};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Motion {
    Discrete { x: i32, y: i32 },
    Smooth { x: f32, y: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Emit {
    Move(PointerAt),
    Button { code: u32, down: bool },
    Scroll(Motion),
    ScrollStop,
    Key { code: u32, down: bool },
}

#[allow(clippy::cast_possible_truncation)]
pub(super) fn narrow(value: f64) -> f32 {
    value as f32
}

fn discrete(delta: i32) -> i32 {
    delta.saturating_mul(V120_PER_LINE).saturating_neg()
}

fn smooth(delta: i32) -> f32 {
    narrow(-smooth_pixels(delta, ScrollUnit::Pixel))
}

pub(super) fn plan(input: &HostInput) -> Vec<Emit> {
    match *input {
        HostInput::Key { usage, down } => evdev_key(usage)
            .map(|code| Emit::Key { code, down })
            .into_iter()
            .collect(),
        HostInput::PointerMove(at) => vec![Emit::Move(at)],
        HostInput::Button { button, down, at } => vec![
            Emit::Move(at),
            Emit::Button {
                code: evdev_button(button),
                down,
            },
        ],
        HostInput::Scroll {
            dx,
            dy,
            unit,
            phase,
            at,
        } => {
            let moving = dx != 0 || dy != 0;
            let stopping = phase == ScrollPhase::MomentumEnded;
            if !moving && !stopping {
                return Vec::new();
            }
            let mut emits = vec![Emit::Move(at)];
            if moving {
                emits.push(Emit::Scroll(match unit {
                    ScrollUnit::Line => Motion::Discrete {
                        x: discrete(dx),
                        y: discrete(dy),
                    },
                    ScrollUnit::Pixel => Motion::Smooth {
                        x: smooth(dx),
                        y: smooth(dy),
                    },
                }));
            }
            if stopping {
                emits.push(Emit::ScrollStop);
            }
            emits
        }
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::MouseButton;
    use openremote_media::keymap::{key, usage};

    use super::*;

    const AT: PointerAt = PointerAt {
        display: 7,
        x: 100,
        y: 200,
    };

    fn scroll(dx: i32, dy: i32, unit: ScrollUnit, phase: ScrollPhase) -> Vec<Emit> {
        plan(&HostInput::Scroll {
            dx,
            dy,
            unit,
            phase,
            at: AT,
        })
    }

    #[test]
    fn a_key_becomes_an_evdev_key_event() {
        assert_eq!(
            plan(&HostInput::Key {
                usage: key(0x04),
                down: true
            }),
            vec![Emit::Key { code: 30, down: true }]
        );
        assert_eq!(
            plan(&HostInput::Key {
                usage: usage::ESCAPE,
                down: false
            }),
            vec![Emit::Key { code: 1, down: false }]
        );
    }

    #[test]
    fn a_key_without_an_evdev_code_is_dropped() {
        assert_eq!(
            plan(&HostInput::Key {
                usage: key(0x03),
                down: true
            }),
            Vec::new()
        );
    }

    #[test]
    fn a_pointer_move_is_only_a_move() {
        assert_eq!(plan(&HostInput::PointerMove(AT)), vec![Emit::Move(AT)]);
    }

    #[test]
    fn a_button_moves_the_pointer_before_it_is_pressed() {
        assert_eq!(
            plan(&HostInput::Button {
                button: MouseButton::Right,
                down: true,
                at: AT
            }),
            vec![
                Emit::Move(AT),
                Emit::Button {
                    code: 0x111,
                    down: true
                }
            ]
        );
    }

    #[test]
    fn wheel_lines_scroll_in_multiples_of_120_against_the_content_direction() {
        assert_eq!(
            scroll(-1, 3, ScrollUnit::Line, ScrollPhase::None),
            vec![Emit::Move(AT), Emit::Scroll(Motion::Discrete { x: 120, y: -360 })]
        );
    }

    #[test]
    fn content_moving_down_and_right_scrolls_negative_pixels() {
        assert_eq!(
            scroll(20, 12, ScrollUnit::Pixel, ScrollPhase::Changed),
            vec![
                Emit::Move(AT),
                Emit::Scroll(Motion::Smooth { x: -20.0, y: -12.0 })
            ]
        );
    }

    #[test]
    fn a_scroll_without_movement_does_nothing_unless_it_ends_a_momentum() {
        assert_eq!(scroll(0, 0, ScrollUnit::Pixel, ScrollPhase::Began), Vec::new());
        assert_eq!(scroll(0, 0, ScrollUnit::Pixel, ScrollPhase::Ended), Vec::new());
        assert_eq!(
            scroll(0, 0, ScrollUnit::Pixel, ScrollPhase::MomentumEnded),
            vec![Emit::Move(AT), Emit::ScrollStop]
        );
    }

    #[test]
    fn the_end_of_a_momentum_stops_the_scroll_after_its_last_movement() {
        assert_eq!(
            scroll(0, 2, ScrollUnit::Pixel, ScrollPhase::MomentumEnded),
            vec![
                Emit::Move(AT),
                Emit::Scroll(Motion::Smooth { x: 0.0, y: -2.0 }),
                Emit::ScrollStop
            ]
        );
    }

    #[test]
    fn a_finger_lift_alone_does_not_stop_the_scroll_because_the_viewer_sends_the_momentum() {
        assert_eq!(
            scroll(0, 5, ScrollUnit::Pixel, ScrollPhase::Ended),
            vec![Emit::Move(AT), Emit::Scroll(Motion::Smooth { x: 0.0, y: -5.0 })]
        );
    }
}
