use std::time::Duration;

use openremote_media::{CallError, HostInput, InputBackend, InputPolicy};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        randr::{ConnectionExt as _, NotifyMask},
        xproto::{
            BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, EventMask, KEY_PRESS_EVENT,
            KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
        },
        xtest::ConnectionExt as _,
    },
};

use super::{
    connection::{Session, failed},
    monitors::{self, Monitor},
};
use crate::{
    error::LinuxError,
    keys::{self, HeldKeys},
    pointer::Region,
    scroll::{LineAccumulator, Lines},
};

const SCROLL_UP: u8 = 4;
const SCROLL_DOWN: u8 = 5;
const SCROLL_LEFT: u8 = 6;
const SCROLL_RIGHT: u8 = 7;
const MAX_CLICKS_PER_EVENT: u32 = 64;
const MAX_REMAPPED_KEYS: usize = 8;
const KEYSYM_RETURN: u32 = 0xff0d;
const KEYSYM_TAB: u32 = 0xff09;
const UNICODE_KEYSYM_BASE: u32 = 0x0100_0000;
const MAPPING_SETTLE: Duration = Duration::from_millis(25);
const NO_SYMBOL: u32 = 0;

pub(super) fn wheel_buttons(lines: Lines) -> Vec<u8> {
    let clicks = |amount: i32, positive: u8, negative: u8| {
        let button = if amount > 0 { positive } else { negative };
        std::iter::repeat_n(button, amount.unsigned_abs().min(MAX_CLICKS_PER_EVENT) as usize)
    };
    clicks(lines.down, SCROLL_UP, SCROLL_DOWN)
        .chain(clicks(lines.right, SCROLL_LEFT, SCROLL_RIGHT))
        .collect()
}

pub(super) fn keysym_for(character: char) -> Option<u32> {
    match character {
        '\n' => Some(KEYSYM_RETURN),
        '\t' => Some(KEYSYM_TAB),
        '\u{20}'..='\u{7e}' | '\u{a0}'..='\u{ff}' => Some(u32::from(character)),
        control if control.is_control() => None,
        other => Some(UNICODE_KEYSYM_BASE + u32::from(other)),
    }
}

pub(super) fn spare_keycodes(first_keycode: u8, keysyms_per_keycode: usize, keysyms: &[u32]) -> Vec<u8> {
    if keysyms_per_keycode == 0 {
        return Vec::new();
    }
    keysyms
        .chunks(keysyms_per_keycode)
        .enumerate()
        .filter(|(_, symbols)| symbols.iter().all(|&symbol| symbol == NO_SYMBOL))
        .filter_map(|(offset, _)| u8::try_from(usize::from(first_keycode) + offset).ok())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct TypingChunk {
    pub(super) mappings: Vec<(u8, u32)>,
    pub(super) presses: Vec<u8>,
}

pub(super) fn plan_typing(text: &str, spare: &[u8]) -> Result<Vec<TypingChunk>, LinuxError> {
    let capacity = spare.len().min(MAX_REMAPPED_KEYS);
    if capacity == 0 {
        return if text.chars().any(|character| keysym_for(character).is_some()) {
            Err(LinuxError::Unavailable("a spare keycode"))
        } else {
            Ok(Vec::new())
        };
    }
    let mut finished = Vec::new();
    let mut current = TypingChunk::default();
    for keysym in text.chars().filter_map(keysym_for) {
        let key = if let Some(&(key, _)) = current.mappings.iter().find(|(_, mapped)| *mapped == keysym) {
            key
        } else {
            if current.mappings.len() >= capacity {
                finished.push(std::mem::take(&mut current));
            }
            let key = spare[current.mappings.len()];
            current.mappings.push((key, keysym));
            key
        };
        current.presses.push(key);
    }
    finished.push(current);
    finished.retain(|chunk| !chunk.presses.is_empty());
    Ok(finished)
}

pub(super) struct X11Input {
    session: Session,
    layout: Option<Vec<Monitor>>,
    held: HeldKeys,
    lines: LineAccumulator,
}

impl X11Input {
    pub(super) fn new() -> Result<Self, LinuxError> {
        let session = Session::open(EventMask::NO_EVENT)?;
        for extension in ["XTEST", "RANDR"] {
            session.require(extension)?;
        }
        let what = "preparing input injection";
        let conn = &session.conn;
        conn.xtest_get_version(2, 2)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?;
        conn.randr_query_version(1, 5)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?;
        conn.randr_select_input(
            session.root,
            NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE | NotifyMask::OUTPUT_CHANGE,
        )
        .map_err(failed(what))?;
        conn.flush().map_err(failed(what))?;
        Ok(Self {
            session,
            layout: None,
            held: HeldKeys::default(),
            lines: LineAccumulator::default(),
        })
    }

    fn region(&mut self, display: u32) -> Result<Region, LinuxError> {
        while let Some(event) = self
            .session
            .conn
            .poll_for_event()
            .map_err(failed("reading X events"))?
        {
            if matches!(event, Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_)) {
                self.layout = None;
            }
        }
        if self.layout.is_none() {
            self.layout = Some(monitors::list(&self.session.conn, self.session.root)?);
        }
        self.layout
            .iter()
            .flatten()
            .find(|monitor| monitor.id() == display)
            .map(|monitor| monitor.region)
            .ok_or(LinuxError::Unavailable("the display under the pointer"))
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<(), LinuxError> {
        self.session
            .conn
            .xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.session.root, x, y, 0)
            .map_err(failed("injecting input"))?;
        Ok(())
    }

    fn move_pointer(&mut self, at: openremote_media::PointerAt) -> Result<(), LinuxError> {
        let region = self.region(at.display)?;
        let (x, y) = region.pixel(at.x, at.y);
        self.fake(MOTION_NOTIFY_EVENT, 0, coordinate(x), coordinate(y))
    }

    fn click(&self, button: u8, down: bool) -> Result<(), LinuxError> {
        self.fake(
            if down {
                BUTTON_PRESS_EVENT
            } else {
                BUTTON_RELEASE_EVENT
            },
            button,
            0,
            0,
        )
    }

    fn key(&self, keycode: u8, down: bool) -> Result<(), LinuxError> {
        self.fake(
            if down { KEY_PRESS_EVENT } else { KEY_RELEASE_EVENT },
            keycode,
            0,
            0,
        )
    }

    fn apply(&mut self, input: &HostInput) -> Result<(), LinuxError> {
        match *input {
            HostInput::PointerMove(at) => self.move_pointer(at),
            HostInput::Button { button, down, at } => {
                self.move_pointer(at)?;
                self.held.button(button, down);
                self.click(keys::x11_button(button), down)
            }
            HostInput::Scroll { dx, dy, unit, at, .. } => {
                self.move_pointer(at)?;
                for button in wheel_buttons(self.lines.lines(dx, dy, unit)) {
                    self.click(button, true)?;
                    self.click(button, false)?;
                }
                Ok(())
            }
            HostInput::Key { usage, down } => {
                let Some(keycode) = keys::xkb_keycode(usage).and_then(|code| u8::try_from(code).ok()) else {
                    tracing::debug!(usage, "dropping a key that has no X keycode");
                    return Ok(());
                };
                self.held.key(usage, down);
                self.key(keycode, down)
            }
        }
    }

    fn sync(&self) -> Result<(), LinuxError> {
        self.session
            .conn
            .get_input_focus()
            .map_err(failed("synchronizing with the X server"))?
            .reply()
            .map_err(failed("synchronizing with the X server"))?;
        Ok(())
    }

    fn type_chunk(&self, chunk: &TypingChunk, keysyms_per_keycode: u8) -> Result<(), LinuxError> {
        let conn = &self.session.conn;
        let what = "typing text";
        for &(keycode, keysym) in &chunk.mappings {
            let symbols = vec![keysym; usize::from(keysyms_per_keycode)];
            conn.change_keyboard_mapping(1, keycode, keysyms_per_keycode, &symbols)
                .map_err(failed(what))?;
        }
        self.sync()?;
        std::thread::sleep(MAPPING_SETTLE);
        for &keycode in &chunk.presses {
            self.key(keycode, true)?;
            self.key(keycode, false)?;
        }
        self.sync()?;
        std::thread::sleep(MAPPING_SETTLE);
        Ok(())
    }

    fn type_all(&self, text: &str) -> Result<(), LinuxError> {
        let what = "typing text";
        let conn = &self.session.conn;
        let setup = conn.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let mapping = conn
            .get_keyboard_mapping(first, last - first + 1)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?;
        let spare = spare_keycodes(first, usize::from(mapping.keysyms_per_keycode), &mapping.keysyms);
        let chunks = plan_typing(text, &spare)?;
        for chunk in &chunks {
            let result = self.type_chunk(chunk, mapping.keysyms_per_keycode);
            for &(keycode, _) in &chunk.mappings {
                let blank = vec![NO_SYMBOL; usize::from(mapping.keysyms_per_keycode)];
                conn.change_keyboard_mapping(1, keycode, mapping.keysyms_per_keycode, &blank)
                    .map_err(failed(what))?;
            }
            result?;
        }
        conn.flush().map_err(failed(what))?;
        Ok(())
    }
}

fn coordinate(value: i32) -> i16 {
    i16::try_from(value.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or_default()
}

fn release_error(error: &LinuxError) {
    tracing::warn!(%error, "could not release a held input");
}

impl InputBackend for X11Input {
    fn policy(&self) -> InputPolicy {
        keys::os_repeat_policy()
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        self.apply(input)?;
        self.session.conn.flush().map_err(failed("injecting input"))?;
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        Ok(self.type_all(text)?)
    }

    fn release_all(&mut self) {
        let (held_keys, held_buttons) = self.held.take();
        for usage in held_keys {
            if let Some(keycode) = keys::xkb_keycode(usage).and_then(|code| u8::try_from(code).ok())
                && let Err(error) = self.key(keycode, false)
            {
                release_error(&error);
            }
        }
        for button in held_buttons {
            if let Err(error) = self.click(keys::x11_button(button), false) {
                release_error(&error);
            }
        }
        if let Err(error) = self.session.conn.flush() {
            tracing::warn!(%error, "could not flush the released inputs");
        }
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_moving_down_scrolls_up_and_content_moving_right_scrolls_left() {
        assert_eq!(wheel_buttons(Lines { right: 0, down: 2 }), [SCROLL_UP, SCROLL_UP]);
        assert_eq!(wheel_buttons(Lines { right: 0, down: -1 }), [SCROLL_DOWN]);
        assert_eq!(wheel_buttons(Lines { right: 1, down: 0 }), [SCROLL_LEFT]);
        assert_eq!(
            wheel_buttons(Lines { right: -2, down: 1 }),
            [SCROLL_UP, SCROLL_RIGHT, SCROLL_RIGHT]
        );
        assert_eq!(wheel_buttons(Lines::default()), Vec::<u8>::new());
    }

    #[test]
    fn a_huge_scroll_is_limited_to_a_burst_of_clicks() {
        assert_eq!(
            wheel_buttons(Lines {
                right: 0,
                down: i32::MAX
            })
            .len(),
            64
        );
        assert_eq!(
            wheel_buttons(Lines {
                right: 0,
                down: i32::MIN
            })
            .len(),
            64
        );
    }

    #[test]
    fn characters_map_to_latin_1_or_unicode_keysyms() {
        assert_eq!(keysym_for('a'), Some(0x61));
        assert_eq!(keysym_for(' '), Some(0x20));
        assert_eq!(keysym_for('\u{e9}'), Some(0xe9));
        assert_eq!(keysym_for('\u{ac00}'), Some(0x0100_ac00));
        assert_eq!(keysym_for('\u{1f600}'), Some(0x0101_f600));
        assert_eq!(keysym_for('\n'), Some(KEYSYM_RETURN));
        assert_eq!(keysym_for('\t'), Some(KEYSYM_TAB));
    }

    #[test]
    fn other_control_characters_are_not_typed() {
        assert_eq!(keysym_for('\r'), None);
        assert_eq!(keysym_for('\u{7f}'), None);
        assert_eq!(keysym_for('\u{85}'), None);
    }

    #[test]
    fn a_keycode_without_any_symbol_is_spare() {
        let keysyms = [1, 2, 0, 0, 3, 0, 0, 0, 0, 0, 0, 4];
        assert_eq!(spare_keycodes(8, 3, &keysyms), [10]);
        assert_eq!(
            spare_keycodes(250, 2, &[0, 0, 0, 0, 0, 0, 0, 0]),
            [250, 251, 252, 253]
        );
        assert_eq!(spare_keycodes(254, 1, &[0, 0, 0]), [254, 255]);
        assert_eq!(spare_keycodes(8, 0, &[0]), Vec::<u8>::new());
    }

    #[test]
    fn repeated_characters_share_one_spare_key() {
        let chunks = plan_typing("aba", &[200, 201]).unwrap();
        assert_eq!(
            chunks,
            [TypingChunk {
                mappings: vec![(200, 0x61), (201, 0x62)],
                presses: vec![200, 201, 200],
            }]
        );
    }

    #[test]
    fn more_distinct_characters_than_spare_keys_use_several_rounds() {
        let spare: Vec<u8> = (200..210).collect();
        let text: String = ('a'..='z').collect();
        let chunks = plan_typing(&text, &spare).unwrap();
        assert_eq!(chunks.len(), 4);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.mappings.len() <= MAX_REMAPPED_KEYS)
        );
        assert_eq!(chunks.iter().map(|chunk| chunk.presses.len()).sum::<usize>(), 26);
        for chunk in &chunks {
            for press in &chunk.presses {
                assert!(chunk.mappings.iter().any(|(key, _)| key == press));
            }
        }
    }

    #[test]
    fn text_without_typable_characters_plans_nothing() {
        assert_eq!(plan_typing("", &[200]).unwrap(), Vec::<TypingChunk>::new());
        assert_eq!(plan_typing("\r\r", &[]).unwrap(), Vec::<TypingChunk>::new());
    }

    #[test]
    fn typing_needs_at_least_one_spare_keycode() {
        assert!(matches!(plan_typing("a", &[]), Err(LinuxError::Unavailable(_))));
    }

    #[test]
    fn coordinates_saturate_at_the_protocol_limits() {
        assert_eq!(coordinate(100_000), i16::MAX);
        assert_eq!(coordinate(-100_000), i16::MIN);
        assert_eq!(coordinate(-3), -3);
    }
}
