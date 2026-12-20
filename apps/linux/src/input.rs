use std::collections::BTreeSet;

use openremote_media::Size;
use openremote_proto::{ui, wire};

const EVDEV_OFFSET: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unit {
    Wheel,
    Surface,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Scale(pub(crate) f64);

impl Scale {
    pub(crate) fn point(self, (x, y): (f64, f64)) -> (f64, f64) {
        (x * self.0, y * self.0)
    }

    pub(crate) fn delta(self, delta: (f64, f64), unit: Unit) -> (f64, f64) {
        match unit {
            Unit::Surface => self.point(delta),
            Unit::Wheel => delta,
        }
    }

    pub(crate) fn size(self, width: i32, height: i32) -> Size {
        Size {
            w: self.pixels(width),
            h: self.pixels(height),
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn pixels(self, logical: i32) -> u32 {
        (f64::from(logical) * self.0)
            .round()
            .clamp(0.0, f64::from(u32::MAX)) as u32
    }
}

#[derive(Debug, Default)]
pub(crate) struct Keys {
    down: BTreeSet<u32>,
}

impl Keys {
    pub(crate) fn press(&mut self, hardware_keycode: u32) -> Option<ui::input::Input> {
        let code = evdev(hardware_keycode)?;
        let repeat = !self.down.insert(code);
        Some(key(code, true, repeat))
    }

    pub(crate) fn release(&mut self, hardware_keycode: u32) -> Option<ui::input::Input> {
        let code = evdev(hardware_keycode)?;
        self.down.remove(&code);
        Some(key(code, false, false))
    }

    pub(crate) fn release_all(&mut self) -> ui::input::Input {
        self.down.clear();
        ui::input::Input::ReleaseAll(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Gesture {
    #[default]
    Idle,
    Starting,
    Moving,
}

#[derive(Debug, Default)]
pub(crate) struct Scrolling {
    gesture: Gesture,
}

impl Scrolling {
    pub(crate) fn begin(&mut self) {
        self.gesture = Gesture::Starting;
    }

    pub(crate) fn scroll(&mut self, dx: f64, dy: f64, unit: Unit, at: (f64, f64)) -> ui::input::Input {
        let phase = match self.gesture {
            Gesture::Idle => wire::ScrollPhase::Unspecified,
            Gesture::Starting => wire::ScrollPhase::Began,
            Gesture::Moving => wire::ScrollPhase::Changed,
        };
        if self.gesture == Gesture::Starting {
            self.gesture = Gesture::Moving;
        }
        scroll(dx, dy, unit, phase, at)
    }

    pub(crate) fn end(&mut self, unit: Unit, at: (f64, f64)) -> Option<ui::input::Input> {
        let moved = self.gesture == Gesture::Moving;
        self.gesture = Gesture::Idle;
        moved.then(|| scroll(0.0, 0.0, unit, wire::ScrollPhase::Ended, at))
    }
}

pub(crate) fn button(gdk_button: u32, down: bool, at: (f64, f64)) -> Option<ui::input::Input> {
    let kind = match gdk_button {
        1 => wire::ButtonKind::Left,
        2 => wire::ButtonKind::Middle,
        3 => wire::ButtonKind::Right,
        8 => wire::ButtonKind::Back,
        9 => wire::ButtonKind::Forward,
        _ => return None,
    };
    Some(ui::input::Input::Button(ui::input::Button {
        button: kind.into(),
        down,
        at: Some(point(at)),
    }))
}

pub(crate) fn pointer(at: (f64, f64)) -> ui::input::Input {
    ui::input::Input::Pointer(point(at))
}

fn evdev(hardware_keycode: u32) -> Option<u32> {
    hardware_keycode
        .checked_sub(EVDEV_OFFSET)
        .filter(|code| *code > 0)
}

fn key(code: u32, down: bool, repeat: bool) -> ui::input::Input {
    ui::input::Input::Key(ui::input::Key { code, down, repeat })
}

#[allow(clippy::cast_possible_truncation)]
fn scroll(dx: f64, dy: f64, unit: Unit, phase: wire::ScrollPhase, at: (f64, f64)) -> ui::input::Input {
    let unit = match unit {
        Unit::Wheel => wire::ScrollUnit::Line,
        Unit::Surface => wire::ScrollUnit::Pixel,
    };
    ui::input::Input::Scroll(ui::input::Scroll {
        dx: -dx as f32,
        dy: -dy as f32,
        unit: unit.into(),
        phase: phase.into(),
        at: Some(point(at)),
    })
}

#[allow(clippy::cast_possible_truncation)]
fn point((x, y): (f64, f64)) -> ui::SurfacePoint {
    ui::SurfacePoint {
        x: x as f32,
        y: y as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A_ON_X11: u32 = 38;
    const KEY_A: u32 = 30;

    fn key_of(input: Option<ui::input::Input>) -> ui::input::Key {
        match input {
            Some(ui::input::Input::Key(key)) => key,
            other => panic!("expected a key, got {other:?}"),
        }
    }

    fn scroll_of(input: ui::input::Input) -> ui::input::Scroll {
        match input {
            ui::input::Input::Scroll(scroll) => scroll,
            other => panic!("expected a scroll, got {other:?}"),
        }
    }

    #[test]
    fn logical_points_and_sizes_become_surface_pixels() {
        let scale = Scale(1.5);
        assert_eq!(scale.point((10.0, 20.0)), (15.0, 30.0));
        assert_eq!(scale.size(1280, 801), Size { w: 1920, h: 1202 });
        assert_eq!(Scale(2.0).size(-4, 0), Size { w: 0, h: 0 });
    }

    #[test]
    fn touchpad_deltas_scale_to_pixels_and_wheel_lines_stay_lines() {
        let scale = Scale(2.0);
        assert_eq!(scale.delta((1.5, -3.0), Unit::Surface), (3.0, -6.0));
        assert_eq!(scale.delta((0.0, 1.0), Unit::Wheel), (0.0, 1.0));
    }

    #[test]
    fn gdk_hardware_keycodes_become_evdev_codes() {
        let mut keys = Keys::default();
        let pressed = key_of(keys.press(KEY_A_ON_X11));
        assert_eq!((pressed.code, pressed.down, pressed.repeat), (KEY_A, true, false));
        let released = key_of(keys.release(KEY_A_ON_X11));
        assert_eq!((released.code, released.down), (KEY_A, false));
    }

    #[test]
    fn keycodes_below_the_evdev_offset_are_ignored() {
        let mut keys = Keys::default();
        assert_eq!(keys.press(8), None);
        assert_eq!(keys.press(3), None);
    }

    #[test]
    fn a_second_press_without_a_release_is_sent_as_a_repeat() {
        let mut keys = Keys::default();
        keys.press(KEY_A_ON_X11);
        assert!(key_of(keys.press(KEY_A_ON_X11)).repeat);
        keys.release(KEY_A_ON_X11);
        assert!(!key_of(keys.press(KEY_A_ON_X11)).repeat);
    }

    #[test]
    fn releasing_everything_forgets_the_held_keys() {
        let mut keys = Keys::default();
        keys.press(KEY_A_ON_X11);
        assert_eq!(keys.release_all(), ui::input::Input::ReleaseAll(()));
        assert!(!key_of(keys.press(KEY_A_ON_X11)).repeat);
    }

    #[test]
    fn gdk_buttons_map_to_wire_buttons_at_the_pointer() {
        let table = [
            (1, wire::ButtonKind::Left),
            (2, wire::ButtonKind::Middle),
            (3, wire::ButtonKind::Right),
            (8, wire::ButtonKind::Back),
            (9, wire::ButtonKind::Forward),
        ];
        for (gdk_button, kind) in table {
            assert_eq!(
                button(gdk_button, true, (10.0, 20.0)),
                Some(ui::input::Input::Button(ui::input::Button {
                    button: kind.into(),
                    down: true,
                    at: Some(ui::SurfacePoint { x: 10.0, y: 20.0 }),
                }))
            );
        }
        assert_eq!(button(4, true, (0.0, 0.0)), None);
    }

    #[test]
    fn a_wheel_scrolls_by_lines_and_a_touchpad_by_pixels_with_gtk_signs_flipped() {
        let mut scrolling = Scrolling::default();
        let wheel = scroll_of(scrolling.scroll(0.0, 1.0, Unit::Wheel, (5.0, 6.0)));
        assert_eq!((wheel.dx, wheel.dy), (0.0, -1.0));
        assert_eq!(wheel.unit(), wire::ScrollUnit::Line);
        assert_eq!(wheel.phase(), wire::ScrollPhase::Unspecified);
        let surface = scroll_of(scrolling.scroll(-3.5, 0.0, Unit::Surface, (5.0, 6.0)));
        assert_eq!((surface.dx, surface.dy), (3.5, 0.0));
        assert_eq!(surface.unit(), wire::ScrollUnit::Pixel);
    }

    #[test]
    fn a_touchpad_gesture_begins_changes_and_ends() {
        let mut scrolling = Scrolling::default();
        scrolling.begin();
        let first = scroll_of(scrolling.scroll(0.0, 2.0, Unit::Surface, (0.0, 0.0)));
        let second = scroll_of(scrolling.scroll(0.0, 2.0, Unit::Surface, (0.0, 0.0)));
        let end = scroll_of(scrolling.end(Unit::Surface, (0.0, 0.0)).unwrap());
        assert_eq!(first.phase(), wire::ScrollPhase::Began);
        assert_eq!(second.phase(), wire::ScrollPhase::Changed);
        assert_eq!(end.phase(), wire::ScrollPhase::Ended);
        assert_eq!((end.dx, end.dy), (0.0, 0.0));
        assert_eq!(
            scroll_of(scrolling.scroll(0.0, 1.0, Unit::Wheel, (0.0, 0.0))).phase(),
            wire::ScrollPhase::Unspecified
        );
    }

    #[test]
    fn a_gesture_that_never_moved_sends_no_end() {
        let mut scrolling = Scrolling::default();
        scrolling.begin();
        assert_eq!(scrolling.end(Unit::Surface, (0.0, 0.0)), None);
    }
}
