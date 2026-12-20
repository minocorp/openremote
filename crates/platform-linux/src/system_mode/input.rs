use evdev::{AbsoluteAxisCode, EventType, KeyCode, RelativeAxisCode};
use openremote_media::{CallError, HostInput, MouseButton, PointerAt, ScrollUnit};

use super::{
    plan::DisplayFacts,
    text::{self, KEY_LEFT_SHIFT},
};
use crate::{
    keys::{HeldKeys, evdev_button, evdev_key},
    pointer::Region,
    scroll::{PIXELS_PER_LINE, V120_PER_LINE},
};

pub(crate) const ABS_MAX: i32 = 65535;
const V120_PER_PIXEL: i32 = V120_PER_LINE / PIXELS_PER_LINE;
const PRESSED: i32 = 1;
const RELEASED: i32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Raw {
    pub(crate) kind: u16,
    pub(crate) code: u16,
    pub(crate) value: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Device {
    Keyboard,
    Tablet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) device: Device,
    pub(crate) events: Vec<Raw>,
}

impl Report {
    fn key(device: Device, code: u16, down: bool) -> Self {
        Self {
            device,
            events: vec![Raw {
                kind: EventType::KEY.0,
                code,
                value: if down { PRESSED } else { RELEASED },
            }],
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Layout {
    regions: Vec<(u32, Region)>,
    bounds: Region,
}

impl Layout {
    pub(crate) fn new(displays: &[DisplayFacts]) -> Self {
        let regions: Vec<(u32, Region)> = displays
            .iter()
            .map(|shown| {
                (
                    shown.id,
                    Region {
                        x: shown.origin.x,
                        y: shown.origin.y,
                        w: shown.size.w,
                        h: shown.size.h,
                    },
                )
            })
            .collect();
        let bounds = bounding_box(regions.iter().map(|(_, region)| *region));
        Self { regions, bounds }
    }

    fn knows(&self, display: u32) -> bool {
        self.regions.iter().any(|(id, _)| *id == display)
    }

    fn absolute(&self, at: PointerAt) -> Option<(i32, i32)> {
        let (_, region) = self.regions.iter().find(|(id, _)| *id == at.display)?;
        let (x, y) = region.point(at.x, at.y);
        Some((
            rescale(x, self.bounds.x, self.bounds.w),
            rescale(y, self.bounds.y, self.bounds.h),
        ))
    }
}

fn bounding_box(regions: impl Iterator<Item = Region>) -> Region {
    let mut bounds: Option<(i32, i32, i64, i64)> = None;
    for region in regions {
        let right = i64::from(region.x) + i64::from(region.w);
        let bottom = i64::from(region.y) + i64::from(region.h);
        bounds = Some(match bounds {
            None => (region.x, region.y, right, bottom),
            Some((x, y, far_x, far_y)) => (
                x.min(region.x),
                y.min(region.y),
                far_x.max(right),
                far_y.max(bottom),
            ),
        });
    }
    let Some((x, y, right, bottom)) = bounds else {
        return Region::default();
    };
    Region {
        x,
        y,
        w: u32::try_from(right - i64::from(x)).unwrap_or(u32::MAX),
        h: u32::try_from(bottom - i64::from(y)).unwrap_or(u32::MAX),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn rescale(pixel: f64, origin: i32, extent: u32) -> i32 {
    if extent <= 1 {
        return 0;
    }
    let spread = (pixel - f64::from(origin)) / f64::from(extent - 1) * f64::from(ABS_MAX);
    spread.round().clamp(0.0, f64::from(ABS_MAX)) as i32
}

#[derive(Debug, Default)]
struct Wheel {
    remainder_x: i32,
    remainder_y: i32,
}

impl Wheel {
    fn report(&mut self, dx: i32, dy: i32, unit: ScrollUnit) -> Option<Report> {
        let scale = match unit {
            ScrollUnit::Line => V120_PER_LINE,
            ScrollUnit::Pixel => V120_PER_PIXEL,
        };
        let horizontal = dx.saturating_neg().saturating_mul(scale);
        let vertical = dy.saturating_mul(scale);
        let mut events = Vec::new();
        push_wheel(
            &mut events,
            &mut self.remainder_y,
            vertical,
            RelativeAxisCode::REL_WHEEL_HI_RES,
            RelativeAxisCode::REL_WHEEL,
        );
        push_wheel(
            &mut events,
            &mut self.remainder_x,
            horizontal,
            RelativeAxisCode::REL_HWHEEL_HI_RES,
            RelativeAxisCode::REL_HWHEEL,
        );
        (!events.is_empty()).then_some(Report {
            device: Device::Tablet,
            events,
        })
    }
}

fn push_wheel(
    events: &mut Vec<Raw>,
    remainder: &mut i32,
    v120: i32,
    high_resolution: RelativeAxisCode,
    notches: RelativeAxisCode,
) {
    if v120 == 0 {
        return;
    }
    events.push(Raw {
        kind: EventType::RELATIVE.0,
        code: high_resolution.0,
        value: v120,
    });
    *remainder = remainder.saturating_add(v120);
    let whole = *remainder / V120_PER_LINE;
    *remainder -= whole * V120_PER_LINE;
    if whole != 0 {
        events.push(Raw {
            kind: EventType::RELATIVE.0,
            code: notches.0,
            value: whole,
        });
    }
}

fn key_code(usage: u32) -> Option<u16> {
    u16::try_from(evdev_key(usage)?).ok()
}

fn button_code(button: MouseButton) -> u16 {
    u16::try_from(evdev_button(button)).unwrap_or(KeyCode::BTN_LEFT.0)
}

#[derive(Debug, Default)]
pub(crate) struct Translator {
    layout: Layout,
    held: HeldKeys,
    wheel: Wheel,
    pointer: Option<(i32, i32)>,
}

impl Translator {
    pub(crate) fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
        self.pointer = None;
    }

    pub(crate) fn wants_layout(&self, input: &HostInput) -> bool {
        match *input {
            HostInput::Key { .. } => false,
            HostInput::Button { down, at, .. } => down || !self.layout.knows(at.display),
            HostInput::Scroll { at, .. } | HostInput::PointerMove(at) => !self.layout.knows(at.display),
        }
    }

    pub(crate) fn translate(&mut self, input: &HostInput) -> Result<Vec<Report>, CallError> {
        let mut reports = Vec::new();
        match *input {
            HostInput::Key { usage, down } => {
                if let Some(code) = key_code(usage) {
                    self.held.key(usage, down);
                    reports.push(Report::key(Device::Keyboard, code, down));
                }
            }
            HostInput::Button { button, down, at } => {
                self.move_to(at, &mut reports)?;
                self.held.button(button, down);
                reports.push(Report::key(Device::Tablet, button_code(button), down));
            }
            HostInput::Scroll { dx, dy, unit, at, .. } => {
                self.move_to(at, &mut reports)?;
                reports.extend(self.wheel.report(dx, dy, unit));
            }
            HostInput::PointerMove(at) => self.move_to(at, &mut reports)?,
        }
        Ok(reports)
    }

    fn move_to(&mut self, at: PointerAt, reports: &mut Vec<Report>) -> Result<(), CallError> {
        let (x, y) = self.layout.absolute(at).ok_or(CallError::NotFound)?;
        if self.pointer.replace((x, y)) != Some((x, y)) {
            reports.push(Report {
                device: Device::Tablet,
                events: vec![
                    Raw {
                        kind: EventType::ABSOLUTE.0,
                        code: AbsoluteAxisCode::ABS_X.0,
                        value: x,
                    },
                    Raw {
                        kind: EventType::ABSOLUTE.0,
                        code: AbsoluteAxisCode::ABS_Y.0,
                        value: y,
                    },
                ],
            });
        }
        Ok(())
    }

    pub(crate) fn release_all(&mut self) -> Vec<Report> {
        let (keys, buttons) = self.held.take();
        let keys = keys
            .into_iter()
            .filter_map(key_code)
            .map(|code| Report::key(Device::Keyboard, code, false));
        let buttons = buttons
            .into_iter()
            .map(|button| Report::key(Device::Tablet, button_code(button), false));
        keys.chain(buttons).collect()
    }
}

pub(crate) fn typed_text(text: &str) -> Vec<Report> {
    let mut reports = Vec::new();
    for stroke in text.chars().filter_map(text::stroke) {
        let keyboard = |code, down| Report::key(Device::Keyboard, code, down);
        if stroke.shift {
            reports.push(keyboard(KEY_LEFT_SHIFT, true));
        }
        reports.push(keyboard(stroke.code, true));
        reports.push(keyboard(stroke.code, false));
        if stroke.shift {
            reports.push(keyboard(KEY_LEFT_SHIFT, false));
        }
    }
    reports
}

#[cfg(test)]
mod tests {
    use openremote_media::{
        Point, ScrollPhase, Size,
        keymap::{key, usage},
    };

    use super::*;

    fn display(id: u32, x: i32, w: u32, h: u32) -> DisplayFacts {
        DisplayFacts {
            id,
            name: format!("DP-{id}"),
            size: Size::new(w, h),
            refresh_millihz: 60_000,
            origin: Point { x, y: 0 },
            is_primary: x == 0,
            is_virtual: false,
            crtc: id,
            capturable: true,
        }
    }

    fn translator(displays: &[DisplayFacts]) -> Translator {
        let mut translator = Translator::default();
        translator.set_layout(Layout::new(displays));
        translator
    }

    fn at(display: u32, x: u16, y: u16) -> PointerAt {
        PointerAt { display, x, y }
    }

    fn values(reports: &[Report]) -> Vec<(Device, u16, i32)> {
        reports
            .iter()
            .flat_map(|report| {
                report
                    .events
                    .iter()
                    .map(|raw| (report.device, raw.code, raw.value))
            })
            .collect()
    }

    fn scroll(dx: i32, dy: i32, unit: ScrollUnit) -> HostInput {
        HostInput::Scroll {
            dx,
            dy,
            unit,
            phase: ScrollPhase::None,
            at: at(1, 0, 0),
        }
    }

    const WHEEL: u16 = RelativeAxisCode::REL_WHEEL.0;
    const WHEEL_HI: u16 = RelativeAxisCode::REL_WHEEL_HI_RES.0;
    const HWHEEL: u16 = RelativeAxisCode::REL_HWHEEL.0;
    const HWHEEL_HI: u16 = RelativeAxisCode::REL_HWHEEL_HI_RES.0;
    const ABS_X: u16 = AbsoluteAxisCode::ABS_X.0;
    const ABS_Y: u16 = AbsoluteAxisCode::ABS_Y.0;

    #[test]
    fn keys_go_to_the_keyboard_by_their_evdev_code() {
        let mut translator = translator(&[]);
        let down = translator
            .translate(&HostInput::Key {
                usage: key(0x04),
                down: true,
            })
            .unwrap();
        let up = translator
            .translate(&HostInput::Key {
                usage: key(0x04),
                down: false,
            })
            .unwrap();
        assert_eq!(values(&down), vec![(Device::Keyboard, 30, 1)]);
        assert_eq!(values(&up), vec![(Device::Keyboard, 30, 0)]);
    }

    #[test]
    fn keys_without_an_evdev_code_are_ignored() {
        let mut translator = translator(&[]);
        let reports = translator
            .translate(&HostInput::Key {
                usage: key(0x03),
                down: true,
            })
            .unwrap();
        assert_eq!(reports, Vec::new());
        assert_eq!(translator.release_all(), Vec::new());
    }

    #[test]
    fn the_pointer_spans_a_single_display_corner_to_corner() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        let corner = translator
            .translate(&HostInput::PointerMove(at(1, 65535, 65535)))
            .unwrap();
        assert_eq!(
            values(&corner),
            vec![(Device::Tablet, ABS_X, 65535), (Device::Tablet, ABS_Y, 65535)]
        );
        let origin = translator
            .translate(&HostInput::PointerMove(at(1, 0, 0)))
            .unwrap();
        assert_eq!(
            values(&origin),
            vec![(Device::Tablet, ABS_X, 0), (Device::Tablet, ABS_Y, 0)]
        );
    }

    #[test]
    fn displays_share_one_absolute_range_over_their_combined_area() {
        let mut translator = translator(&[display(1, 0, 1000, 500), display(2, 1000, 1001, 500)]);
        let second_left = translator
            .translate(&HostInput::PointerMove(at(2, 0, 0)))
            .unwrap();
        let expected = 32768;
        assert_eq!(values(&second_left)[0], (Device::Tablet, ABS_X, expected));
        let second_right = translator
            .translate(&HostInput::PointerMove(at(2, 65535, 65535)))
            .unwrap();
        assert_eq!(
            values(&second_right),
            vec![(Device::Tablet, ABS_X, 65535), (Device::Tablet, ABS_Y, 65535)]
        );
    }

    #[test]
    fn an_unchanged_pointer_position_produces_no_report() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        assert_eq!(
            translator
                .translate(&HostInput::PointerMove(at(1, 10, 10)))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            translator
                .translate(&HostInput::PointerMove(at(1, 10, 10)))
                .unwrap(),
            Vec::new()
        );
    }

    #[test]
    fn an_unknown_display_is_not_found() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        assert_eq!(
            translator.translate(&HostInput::PointerMove(at(9, 0, 0))),
            Err(CallError::NotFound)
        );
    }

    #[test]
    fn a_click_moves_the_pointer_first_and_then_presses_the_button() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        let reports = translator
            .translate(&HostInput::Button {
                button: MouseButton::Right,
                down: true,
                at: at(1, 65535, 0),
            })
            .unwrap();
        assert_eq!(reports.len(), 2);
        assert_eq!(
            values(&reports),
            vec![
                (Device::Tablet, ABS_X, 65535),
                (Device::Tablet, ABS_Y, 0),
                (Device::Tablet, 0x111, 1),
            ]
        );
    }

    #[test]
    fn positive_vertical_scroll_moves_the_content_down_which_is_the_wheel_away_from_the_user() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        let reports = translator.translate(&scroll(0, 2, ScrollUnit::Line)).unwrap();
        assert_eq!(
            values(&reports)[2..],
            [(Device::Tablet, WHEEL_HI, 240), (Device::Tablet, WHEEL, 2)]
        );
    }

    #[test]
    fn positive_horizontal_scroll_moves_the_content_right_which_is_the_wheel_tilted_left() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        let reports = translator.translate(&scroll(1, 0, ScrollUnit::Line)).unwrap();
        assert_eq!(
            values(&reports)[2..],
            [(Device::Tablet, HWHEEL_HI, -120), (Device::Tablet, HWHEEL, -1)]
        );
    }

    #[test]
    fn pixel_scrolling_is_high_resolution_and_whole_notches_follow_when_enough_has_built_up() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        let first = translator.translate(&scroll(0, 10, ScrollUnit::Pixel)).unwrap();
        assert_eq!(values(&first)[2..], [(Device::Tablet, WHEEL_HI, 80)]);
        let second = translator.translate(&scroll(0, 10, ScrollUnit::Pixel)).unwrap();
        assert_eq!(
            values(&second),
            vec![(Device::Tablet, WHEEL_HI, 80), (Device::Tablet, WHEEL, 1)]
        );
    }

    #[test]
    fn upward_pixel_scrolling_builds_up_negative_notches() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        translator.translate(&scroll(0, -10, ScrollUnit::Pixel)).unwrap();
        let second = translator.translate(&scroll(0, -10, ScrollUnit::Pixel)).unwrap();
        assert_eq!(
            values(&second),
            vec![(Device::Tablet, WHEEL_HI, -80), (Device::Tablet, WHEEL, -1)]
        );
    }

    #[test]
    fn a_scroll_of_nothing_is_not_reported() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        translator
            .translate(&HostInput::PointerMove(at(1, 0, 0)))
            .unwrap();
        assert_eq!(
            translator.translate(&scroll(0, 0, ScrollUnit::Pixel)).unwrap(),
            Vec::new()
        );
    }

    #[test]
    fn releasing_everything_lifts_the_held_keys_and_buttons() {
        let mut translator = translator(&[display(1, 0, 1920, 1080)]);
        translator
            .translate(&HostInput::Key {
                usage: usage::LEFT_SHIFT,
                down: true,
            })
            .unwrap();
        translator
            .translate(&HostInput::Key {
                usage: key(0x04),
                down: true,
            })
            .unwrap();
        translator
            .translate(&HostInput::Button {
                button: MouseButton::Left,
                down: true,
                at: at(1, 0, 0),
            })
            .unwrap();
        let released = values(&translator.release_all());
        assert_eq!(
            released,
            vec![
                (Device::Keyboard, 42, 0),
                (Device::Keyboard, 30, 0),
                (Device::Tablet, 0x110, 0),
            ]
        );
        assert_eq!(translator.release_all(), Vec::new());
    }

    #[test]
    fn the_layout_is_refreshed_for_unknown_displays_and_button_presses_only() {
        let translator = translator(&[display(1, 0, 1920, 1080)]);
        let wants = |input| translator.wants_layout(&input);
        assert!(!wants(HostInput::PointerMove(at(1, 0, 0))));
        assert!(wants(HostInput::PointerMove(at(2, 0, 0))));
        assert!(wants(HostInput::Button {
            button: MouseButton::Left,
            down: true,
            at: at(1, 0, 0)
        }));
        assert!(!wants(HostInput::Button {
            button: MouseButton::Left,
            down: false,
            at: at(1, 0, 0)
        }));
        assert!(!wants(HostInput::Key {
            usage: key(0x04),
            down: true
        }));
        assert!(!wants(scroll(0, 1, ScrollUnit::Line)));
    }

    #[test]
    fn typed_text_shifts_capitals_and_drops_what_the_layout_cannot_type() {
        let reports = typed_text("aB한");
        assert_eq!(
            values(&reports),
            vec![
                (Device::Keyboard, 30, 1),
                (Device::Keyboard, 30, 0),
                (Device::Keyboard, 42, 1),
                (Device::Keyboard, 48, 1),
                (Device::Keyboard, 48, 0),
                (Device::Keyboard, 42, 0),
            ]
        );
    }

    #[test]
    fn empty_text_types_nothing() {
        assert_eq!(typed_text(""), Vec::new());
    }

    #[test]
    fn an_empty_layout_has_no_bounds() {
        assert_eq!(Layout::new(&[]).bounds, Region::default());
    }

    #[test]
    fn displays_report_known_ids_only() {
        let layout = Layout::new(&[display(5, 0, 10, 10)]);
        assert!(layout.knows(5));
        assert!(!layout.knows(6));
    }
}
