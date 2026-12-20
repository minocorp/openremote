mod keyboard;
mod mouse;
mod sources;
mod switch;
mod text;

use objc2_app_kit::NSEvent;
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMouseButton,
};
use openremote_media::{
    CallError, HostInput, InputBackend, InputPolicy, MouseButton, PointerAt, RepeatPolicy, ScrollPhase,
    ScrollUnit,
    keymap::{NativeKeys, key, usage},
};

use crate::{
    cursor, display_ids,
    error::AppleError,
    input::{
        keyboard::{Keyboard, Stroke, StrokeKind},
        mouse::{Mouse, ScrollFields},
        switch::{SourceSwitcher, SwitchKey},
    },
    system,
};

const KEY_V: u32 = key(0x19);
const MICROS_PER_SECOND: f64 = 1_000_000.0;

pub struct EventInputBackend {
    events: EventSource,
    keyboard: Keyboard,
    mouse: Mouse,
    switcher: SourceSwitcher,
}

struct EventSource(CFRetained<CGEventSource>);

unsafe impl Send for EventSource {}

impl EventInputBackend {
    pub fn new() -> Result<Self, AppleError> {
        Ok(Self {
            events: EventSource::new()?,
            keyboard: Keyboard::default(),
            mouse: Mouse::default(),
            switcher: SourceSwitcher::default(),
        })
    }

    fn key(&mut self, usage: u32, down: bool) -> Result<(), CallError> {
        let switch = match usage {
            usage::LANG1 => Some(SwitchKey::Toggle),
            usage::LANG2 => Some(SwitchKey::Latin),
            _ => None,
        };
        if let Some(switch) = switch {
            if down {
                sources::switch(&mut self.switcher, switch);
            }
            return Ok(());
        }
        let code = NativeKeys::Mac
            .from_usage(usage)
            .and_then(|code| u16::try_from(code).ok())
            .ok_or(CallError::Unsupported)?;
        match self.keyboard.press(code, down) {
            Some(stroke) => Ok(self.events.key(stroke)?),
            None => Ok(()),
        }
    }

    fn move_to(&mut self, point: CGPoint) -> Result<(), AppleError> {
        match self.mouse.move_to(point) {
            Some(motion) => self.events.mouse(
                motion.kind,
                point,
                motion.button,
                None,
                self.keyboard.modifier_flags(),
            ),
            None => Ok(()),
        }
    }

    fn button(&mut self, button: MouseButton, down: bool, at: PointerAt) -> Result<(), CallError> {
        let point = global_point(at)?;
        self.move_to(point)?;
        let press = self
            .mouse
            .press(button, down, point, system::monotonic_us(), double_click_us());
        match press {
            Some(press) => Ok(self.events.mouse(
                press.kind,
                point,
                press.button,
                Some(press.clicks),
                self.keyboard.modifier_flags(),
            )?),
            None => Ok(()),
        }
    }

    fn scroll(
        &mut self,
        delta: (i32, i32),
        unit: ScrollUnit,
        phase: ScrollPhase,
        at: PointerAt,
    ) -> Result<(), CallError> {
        let point = global_point(at)?;
        self.move_to(point)?;
        let fields = mouse::scroll_fields(unit, phase);
        Ok(self
            .events
            .scroll(delta, &fields, point, self.keyboard.modifier_flags())?)
    }
}

impl std::fmt::Debug for EventInputBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EventInputBackend")
            .finish_non_exhaustive()
    }
}

impl InputBackend for EventInputBackend {
    fn policy(&self) -> InputPolicy {
        input_policy(NSEvent::keyRepeatDelay(), NSEvent::keyRepeatInterval())
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        match *input {
            HostInput::Key { usage, down } => self.key(usage, down),
            HostInput::Button { button, down, at } => self.button(button, down, at),
            HostInput::Scroll {
                dx,
                dy,
                unit,
                phase,
                at,
            } => self.scroll((dx, dy), unit, phase, at),
            HostInput::PointerMove(at) => Ok(self.move_to(global_point(at)?)?),
        }
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        let chunks = text::unicode_chunks(text).ok_or(CallError::Unsupported)?;
        for chunk in chunks {
            self.events.text(&chunk)?;
        }
        Ok(())
    }

    fn release_all(&mut self) {
        let strokes = self.keyboard.release_all();
        let point = self.mouse.position().unwrap_or_else(cursor::global_location);
        let mut released: Vec<Result<(), AppleError>> = strokes
            .into_iter()
            .map(|stroke| self.events.key(stroke))
            .collect();
        for button in self.mouse.release_all() {
            released.push(self.events.mouse(
                mouse::event_type(button, mouse::Motion::Up),
                point,
                mouse::button_number(button),
                Some(1),
                CGEventFlags::empty(),
            ));
        }
        if let Some(Err(error)) = released.into_iter().find(Result::is_err) {
            tracing::warn!(%error, "could not release every held key and button");
        }
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

impl EventSource {
    fn new() -> Result<Self, AppleError> {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .ok_or(AppleError::Unavailable("event source"))?;
        CGEventSource::set_local_events_suppression_interval(Some(&source), 0.0);
        Ok(Self(source))
    }

    fn key(&self, stroke: Stroke) -> Result<(), AppleError> {
        let down = !matches!(stroke.kind, StrokeKind::Up);
        let event = CGEvent::new_keyboard_event(Some(&self.0), stroke.code, down)
            .ok_or(AppleError::Unavailable("keyboard event"))?;
        match stroke.kind {
            StrokeKind::Modifier => CGEvent::set_type(Some(&event), CGEventType::FlagsChanged),
            StrokeKind::Down { repeat: true } => {
                CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventAutorepeat, 1);
            }
            StrokeKind::Down { repeat: false } | StrokeKind::Up => {}
        }
        CGEvent::set_flags(Some(&event), stroke.flags);
        post(&event);
        Ok(())
    }

    fn mouse(
        &self,
        kind: CGEventType,
        point: CGPoint,
        button: CGMouseButton,
        clicks: Option<i64>,
        flags: CGEventFlags,
    ) -> Result<(), AppleError> {
        let event = CGEvent::new_mouse_event(Some(&self.0), kind, point, button)
            .ok_or(AppleError::Unavailable("mouse event"))?;
        if let Some(clicks) = clicks {
            CGEvent::set_integer_value_field(Some(&event), CGEventField::MouseEventClickState, clicks);
        }
        CGEvent::set_flags(Some(&event), flags);
        post(&event);
        Ok(())
    }

    fn scroll(
        &self,
        (dx, dy): (i32, i32),
        fields: &ScrollFields,
        point: CGPoint,
        flags: CGEventFlags,
    ) -> Result<(), AppleError> {
        let event = CGEvent::new_scroll_wheel_event2(Some(&self.0), fields.unit, 2, dy, dx, 0)
            .ok_or(AppleError::Unavailable("scroll event"))?;
        CGEvent::set_location(Some(&event), point);
        CGEvent::set_flags(Some(&event), flags);
        let set = |field, value: u32| CGEvent::set_integer_value_field(Some(&event), field, i64::from(value));
        set(
            CGEventField::ScrollWheelEventIsContinuous,
            u32::from(fields.continuous),
        );
        set(CGEventField::ScrollWheelEventScrollPhase, fields.phase.0);
        set(CGEventField::ScrollWheelEventMomentumPhase, fields.momentum.0);
        post(&event);
        Ok(())
    }

    fn text(&self, units: &[u16]) -> Result<(), AppleError> {
        for down in [true, false] {
            let event = CGEvent::new_keyboard_event(Some(&self.0), 0, down)
                .ok_or(AppleError::Unavailable("keyboard event"))?;
            unsafe { CGEvent::keyboard_set_unicode_string(Some(&event), units.len() as _, units.as_ptr()) };
            post(&event);
        }
        Ok(())
    }
}

fn post(event: &CGEvent) {
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(event));
}

fn global_point(at: PointerAt) -> Result<CGPoint, CallError> {
    let display = display_ids::native_id(at.display).ok_or(CallError::NotFound)?;
    Ok(mouse::global_point(at.x, at.y, cursor::display_bounds(display)))
}

fn double_click_us() -> u64 {
    seconds_to_micros(NSEvent::doubleClickInterval())
}

pub(crate) fn input_policy(delay_seconds: f64, interval_seconds: f64) -> InputPolicy {
    InputPolicy {
        repeat: RepeatPolicy::HostGenerates {
            delay_ms: whole_millis(delay_seconds),
            interval_ms: whole_millis(interval_seconds),
        },
        paste_shortcut: vec![usage::LEFT_GUI, KEY_V],
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole_millis(seconds: f64) -> u32 {
    let millis = (seconds * 1000.0).round();
    if millis.is_finite() {
        millis.clamp(1.0, f64::from(u32::MAX)) as u32
    } else {
        1
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn seconds_to_micros(seconds: f64) -> u64 {
    let micros = (seconds * MICROS_PER_SECOND).round();
    if micros.is_finite() && micros > 0.0 {
        micros as u64
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_repeats_keys_with_the_users_delay_and_interval() {
        assert_eq!(
            input_policy(0.225, 0.03).repeat,
            RepeatPolicy::HostGenerates {
                delay_ms: 225,
                interval_ms: 30
            }
        );
    }

    #[test]
    fn repeat_times_never_reach_zero_or_overflow() {
        assert_eq!(whole_millis(0.0), 1);
        assert_eq!(whole_millis(-3.0), 1);
        assert_eq!(whole_millis(f64::NAN), 1);
        assert_eq!(whole_millis(1e12), u32::MAX);
    }

    #[test]
    fn pasting_on_a_mac_is_command_v() {
        assert_eq!(
            input_policy(0.5, 0.1).paste_shortcut,
            [usage::LEFT_GUI, key(0x19)]
        );
    }

    #[test]
    fn the_double_click_interval_converts_to_microseconds() {
        assert_eq!(seconds_to_micros(0.5), 500_000);
        assert_eq!(seconds_to_micros(-1.0), 0);
    }

    #[test]
    fn the_users_repeat_settings_are_readable() {
        let policy = EventInputBackend::new().unwrap().policy();
        let RepeatPolicy::HostGenerates {
            delay_ms,
            interval_ms,
        } = policy.repeat
        else {
            panic!("macOS hosts generate repeats");
        };
        assert!(delay_ms >= interval_ms && interval_ms >= 1);
    }

    #[test]
    fn secure_attention_is_a_windows_feature() {
        assert_eq!(
            EventInputBackend::new().unwrap().secure_attention(),
            Err(CallError::Unsupported)
        );
    }

    #[test]
    fn text_with_line_breaks_falls_back_to_pasting() {
        assert_eq!(
            EventInputBackend::new().unwrap().type_text("two\nlines"),
            Err(CallError::Unsupported)
        );
    }

    #[test]
    fn keys_without_a_mac_key_code_are_unsupported() {
        let mut backend = EventInputBackend::new().unwrap();
        let unknown = HostInput::Key {
            usage: key(0xa5),
            down: true,
        };
        assert_eq!(backend.inject(&unknown), Err(CallError::Unsupported));
    }

    #[test]
    fn pointers_on_unknown_displays_are_not_found() {
        let mut backend = EventInputBackend::new().unwrap();
        let nowhere = HostInput::PointerMove(PointerAt {
            display: 65_000,
            x: 0,
            y: 0,
        });
        assert_eq!(backend.inject(&nowhere), Err(CallError::NotFound));
    }

    #[test]
    #[ignore = "moves the real pointer and types into the focused app; needs Accessibility permission"]
    fn injected_events_reach_the_session() {
        let mut backend = EventInputBackend::new().unwrap();
        let at = PointerAt {
            display: display_ids::wire_id(objc2_core_graphics::CGMainDisplayID()).unwrap(),
            x: 32768,
            y: 32768,
        };
        backend.inject(&HostInput::PointerMove(at)).unwrap();
        let location = cursor::global_location();
        let expected = global_point(at).unwrap();
        assert!((location.x - expected.x).abs() < 1.0 && (location.y - expected.y).abs() < 1.0);
        backend.release_all();
    }

    #[test]
    #[ignore = "switches the real input source; needs the main thread's run loop and a CJKV input source enabled"]
    fn the_hangul_key_toggles_the_input_source() {
        let mut backend = EventInputBackend::new().unwrap();
        backend
            .inject(&HostInput::Key {
                usage: usage::LANG1,
                down: true,
            })
            .unwrap();
    }
}
