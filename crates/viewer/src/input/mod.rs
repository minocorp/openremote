mod geometry;
mod keyboard;

use openremote_media::keymap::NativeKeys;
use openremote_media::{MouseButton, ScrollPhase, ScrollUnit, Size};
use openremote_proto::datagram::{CursorPosition, PointerMove};
use openremote_proto::{ConvertError, WireEnum, ui, wire};

pub use self::geometry::SurfacePoint;
pub(crate) use self::geometry::Viewport;
use self::keyboard::{KeyOutcome, Keyboard};
use crate::host::KeyboardPrefs;

const DEFAULT_FRAME_US: u64 = 16_667;
const WIRE_STEPS_PER_LINE: f64 = 120.0;

#[derive(Debug, Clone, PartialEq)]
pub enum ShellInput {
    Key {
        code: u32,
        down: bool,
        repeat: bool,
    },
    Button {
        button: MouseButton,
        down: bool,
        at: SurfacePoint,
    },
    Scroll {
        dx: f32,
        dy: f32,
        unit: ScrollUnit,
        phase: ScrollPhase,
        at: SurfacePoint,
    },
    Pointer(SurfacePoint),
    Text(String),
    ReleaseAll,
}

impl TryFrom<ui::Input> for ShellInput {
    type Error = ConvertError;

    fn try_from(input: ui::Input) -> Result<Self, ConvertError> {
        use ui::input::Input;
        let at = |point: Option<ui::SurfacePoint>| {
            point
                .map(|point| SurfacePoint {
                    x: point.x,
                    y: point.y,
                })
                .ok_or(ConvertError::Missing("at"))
        };
        Ok(match input.input.ok_or(ConvertError::Missing("input"))? {
            Input::Key(key) => Self::Key {
                code: key.code,
                down: key.down,
                repeat: key.repeat,
            },
            Input::Button(button) => Self::Button {
                button: MouseButton::from_wire(button.button)?,
                down: button.down,
                at: at(button.at)?,
            },
            Input::Scroll(scroll) => Self::Scroll {
                dx: scroll.dx,
                dy: scroll.dy,
                unit: ScrollUnit::from_wire(scroll.unit)?,
                phase: ScrollPhase::from_wire(scroll.phase)?,
                at: at(scroll.at)?,
            },
            Input::Pointer(point) => Self::Pointer(SurfacePoint {
                x: point.x,
                y: point.y,
            }),
            Input::Text(text) => Self::Text(text),
            Input::ReleaseAll(()) => Self::ReleaseAll,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InputOut {
    Stream(wire::InputEvent),
    Pointer(PointerMove),
    Escape,
}

#[derive(Debug)]
pub(crate) struct InputMapper {
    keyboard: Keyboard,
    native: NativeKeys,
    enabled: bool,
    seq: u32,
    display: Option<u16>,
    stream: Option<Size>,
    surface: Option<Size>,
    frame_us: u64,
    last_pointer_us: Option<u64>,
    pending: Option<SurfacePoint>,
    carry: (f64, f64),
}

impl InputMapper {
    pub(crate) fn new(native: NativeKeys, prefs: KeyboardPrefs) -> Self {
        Self {
            keyboard: Keyboard::new(native, prefs),
            native,
            enabled: false,
            seq: 0,
            display: None,
            stream: None,
            surface: None,
            frame_us: DEFAULT_FRAME_US,
            last_pointer_us: None,
            pending: None,
            carry: (0.0, 0.0),
        }
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.pending = None;
    }

    pub(crate) fn set_prefs(&mut self, prefs: KeyboardPrefs) {
        self.keyboard.set_prefs(prefs);
    }

    pub(crate) fn set_stream(&mut self, display: u32, size: Size) {
        self.display = u16::try_from(display).ok();
        self.stream = Some(size);
    }

    pub(crate) fn set_surface(&mut self, surface: Option<Size>, refresh_millihz: u32) {
        self.surface = surface;
        self.frame_us = match refresh_millihz {
            0 => DEFAULT_FRAME_US,
            millihz => 1_000_000_000 / u64::from(millihz),
        };
    }

    pub(crate) fn resize_surface(&mut self, size: Size) {
        self.surface = Some(size);
    }

    pub(crate) fn resize_surface_away(&mut self) {
        self.surface = None;
        self.pending = None;
    }

    pub(crate) fn restart(&mut self) {
        self.seq = 0;
        self.keyboard.reset();
        self.pending = None;
        self.last_pointer_us = None;
        self.carry = (0.0, 0.0);
    }

    pub(crate) fn handle(&mut self, now_us: u64, input: ShellInput, out: &mut Vec<InputOut>) {
        match input {
            ShellInput::Key { repeat: true, .. } => {}
            ShellInput::Key { code, down, .. } => self.key(code, down, out),
            ShellInput::Pointer(point) => self.pointer(now_us, point, out),
            ShellInput::Button { button, down, at } => {
                let event = wire::input_event::Event::Button(wire::Button {
                    button: button.to_wire(),
                    down,
                    at: None,
                });
                self.positioned(event, at, out);
            }
            ShellInput::Scroll {
                dx,
                dy,
                unit,
                phase,
                at,
            } => {
                let scale = scroll_scale(self.native, unit);
                let (dx, dy) = self.carry_scroll(f64::from(dx) * scale, f64::from(dy) * scale);
                let event = wire::input_event::Event::Scroll(wire::Scroll {
                    dx,
                    dy,
                    unit: unit.to_wire(),
                    phase: phase.to_wire(),
                    at: None,
                });
                self.positioned(event, at, out);
            }
            ShellInput::Text(utf8) => self.emit(wire::input_event::Event::Text(wire::Text { utf8 }), out),
            ShellInput::ReleaseAll => {
                self.keyboard.reset();
                self.emit(wire::input_event::Event::ReleaseAll(wire::ReleaseAll {}), out);
            }
        }
    }

    pub(crate) fn secure_attention(&mut self, out: &mut Vec<InputOut>) {
        self.emit(
            wire::input_event::Event::SecureAttention(wire::SecureAttention {}),
            out,
        );
    }

    pub(crate) fn flush(&mut self, now_us: u64, out: &mut Vec<InputOut>) {
        if self.next_deadline().is_some_and(|due| due <= now_us)
            && let Some(point) = self.pending.take()
        {
            self.send_pointer(now_us, point, out);
        }
    }

    pub(crate) fn next_deadline(&self) -> Option<u64> {
        self.pending.map(|_| self.pointer_due())
    }

    pub(crate) fn cursor(&self, position: &CursorPosition) -> Option<SurfacePoint> {
        if self.seq > position.applied_input_seq || self.display != Some(position.display) {
            return None;
        }
        Some(self.viewport()?.to_surface(position.x, position.y))
    }

    fn key(&mut self, code: u32, down: bool, out: &mut Vec<InputOut>) {
        match self.keyboard.key(code, down) {
            KeyOutcome::Send(keys) => {
                for key in keys {
                    self.emit(wire::input_event::Event::Key(key), out);
                }
            }
            KeyOutcome::Escape => {
                self.keyboard.release_remote();
                self.emit(wire::input_event::Event::ReleaseAll(wire::ReleaseAll {}), out);
                out.push(InputOut::Escape);
            }
            KeyOutcome::Ignore => {}
        }
    }

    fn pointer(&mut self, now_us: u64, point: SurfacePoint, out: &mut Vec<InputOut>) {
        if !self.enabled {
            return;
        }
        if self.last_pointer_us.is_none() || now_us >= self.pointer_due() {
            self.send_pointer(now_us, point, out);
        } else {
            self.pending = Some(point);
        }
    }

    fn pointer_due(&self) -> u64 {
        self.last_pointer_us.map_or(0, |last| last + self.frame_us)
    }

    fn send_pointer(&mut self, now_us: u64, point: SurfacePoint, out: &mut Vec<InputOut>) {
        let (Some(display), Some(viewport)) = (self.display, self.viewport()) else {
            return;
        };
        let (x, y) = viewport.to_display(point);
        self.last_pointer_us = Some(now_us);
        self.seq += 1;
        out.push(InputOut::Pointer(PointerMove {
            display,
            seq: self.seq,
            x,
            y,
        }));
    }

    fn positioned(&mut self, mut event: wire::input_event::Event, at: SurfacePoint, out: &mut Vec<InputOut>) {
        let (Some(display), Some(viewport)) = (self.display, self.viewport()) else {
            return;
        };
        self.pending = None;
        let (x, y) = viewport.to_display(at);
        let position = Some(wire::PointerPosition {
            display: u32::from(display),
            x: u32::from(x),
            y: u32::from(y),
        });
        match &mut event {
            wire::input_event::Event::Button(button) => button.at = position,
            wire::input_event::Event::Scroll(scroll) => scroll.at = position,
            _ => {}
        }
        self.emit(event, out);
    }

    fn carry_scroll(&mut self, dx: f64, dy: f64) -> (i32, i32) {
        let x = self.carry.0 + dx;
        let y = self.carry.1 + dy;
        let (whole_x, whole_y) = (x.trunc(), y.trunc());
        self.carry = (x - whole_x, y - whole_y);
        (saturate(whole_x), saturate(whole_y))
    }

    fn emit(&mut self, event: wire::input_event::Event, out: &mut Vec<InputOut>) {
        if !self.enabled {
            return;
        }
        self.seq += 1;
        out.push(InputOut::Stream(wire::InputEvent {
            seq: self.seq,
            event: Some(event),
        }));
    }

    fn viewport(&self) -> Option<Viewport> {
        Some(Viewport::new(self.stream?, self.surface?))
    }
}

fn scroll_scale(native: NativeKeys, unit: ScrollUnit) -> f64 {
    match (unit, native) {
        (ScrollUnit::Line, NativeKeys::Mac | NativeKeys::Ipad | NativeKeys::Evdev) => WIRE_STEPS_PER_LINE,
        (ScrollUnit::Line, NativeKeys::Windows) | (ScrollUnit::Pixel, _) => 1.0,
    }
}

#[expect(clippy::cast_possible_truncation)]
fn saturate(value: f64) -> i32 {
    value.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

#[cfg(test)]
mod tests;
