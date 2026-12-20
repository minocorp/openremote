use std::fmt::Write;

use xkbcommon::xkb::{self, Keycode, Keysym};

use crate::error::LinuxError;

const BATCH_KEYS: usize = 200;
const FIRST_XKB_KEYCODE: u32 = 9;
const XKB_KEYCODE_OFFSET: u32 = 8;
const KEYSYM_RETURN: u32 = 0xff0d;
const KEYSYM_TAB: u32 = 0xff09;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TypingBatch {
    pub(crate) keysyms: Vec<Keysym>,
    pub(crate) strokes: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Modifiers {
    pub(crate) depressed: u32,
    pub(crate) latched: u32,
    pub(crate) locked: u32,
    pub(crate) group: u32,
}

pub(crate) fn plan_typing(text: &str) -> Vec<TypingBatch> {
    let mut batches: Vec<TypingBatch> = Vec::new();
    for keysym in text.chars().filter_map(keysym_of) {
        if batches
            .last()
            .is_none_or(|batch| batch.keysyms.len() >= BATCH_KEYS && !batch.keysyms.contains(&keysym))
        {
            batches.push(TypingBatch {
                keysyms: Vec::new(),
                strokes: Vec::new(),
            });
        }
        if let Some(batch) = batches.last_mut() {
            let index = batch
                .keysyms
                .iter()
                .position(|&known| known == keysym)
                .unwrap_or_else(|| {
                    batch.keysyms.push(keysym);
                    batch.keysyms.len() - 1
                });
            batch.strokes.push(evdev_of_slot(index));
        }
    }
    batches
}

fn evdev_of_slot(index: usize) -> u32 {
    u32::try_from(index).unwrap_or_default() + FIRST_XKB_KEYCODE - XKB_KEYCODE_OFFSET
}

fn keysym_of(character: char) -> Option<Keysym> {
    let raw = match character {
        '\n' => KEYSYM_RETURN,
        '\t' => KEYSYM_TAB,
        control if control.is_control() => return None,
        other => xkb::utf32_to_keysym(u32::from(other)).raw(),
    };
    (raw != 0).then(|| Keysym::new(raw))
}

pub(crate) fn temporary_keymap(keysyms: &[Keysym]) -> String {
    let mut keycodes = String::new();
    let mut symbols = String::new();
    for (index, keysym) in keysyms.iter().enumerate() {
        let keycode = u32::try_from(index).unwrap_or_default() + FIRST_XKB_KEYCODE;
        let _ = writeln!(keycodes, "<K{index}> = {keycode};");
        let _ = writeln!(
            symbols,
            "key <K{index}> {{ type = \"ONE_LEVEL\", symbols[Group1] = [ {} ] }};",
            xkb::keysym_get_name(*keysym)
        );
    }
    format!(
        "xkb_keymap {{\n\
         xkb_keycodes \"typing\" {{\nminimum = 8;\nmaximum = 255;\n{keycodes}}};\n\
         xkb_types \"typing\" {{\ntype \"ONE_LEVEL\" {{\nmodifiers = none;\nmap[none] = Level1;\n}};\n}};\n\
         xkb_compat \"typing\" {{\n}};\n\
         xkb_symbols \"typing\" {{\n{symbols}}};\n\
         }};\n"
    )
}

pub(crate) struct Keyboard {
    keymap_text: String,
    state: xkb::State,
}

impl Keyboard {
    pub(crate) fn new(seat_keymap: Option<String>) -> Result<Self, LinuxError> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let from_seat = seat_keymap.and_then(|text| {
            xkb::Keymap::new_from_string(
                &context,
                text,
                xkb::KEYMAP_FORMAT_TEXT_V1,
                xkb::KEYMAP_COMPILE_NO_FLAGS,
            )
        });
        let keymap = match from_seat {
            Some(keymap) => keymap,
            None => {
                xkb::Keymap::new_from_names(&context, "", "", "us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS)
                    .ok_or(LinuxError::Unavailable("an xkb keymap"))?
            }
        };
        Ok(Self {
            keymap_text: keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1),
            state: xkb::State::new(&keymap),
        })
    }

    pub(crate) fn keymap_text(&self) -> &str {
        &self.keymap_text
    }

    pub(crate) fn press(&mut self, evdev: u32, down: bool) -> Option<Modifiers> {
        let direction = if down {
            xkb::KeyDirection::Down
        } else {
            xkb::KeyDirection::Up
        };
        let changed = self
            .state
            .update_key(Keycode::new(evdev + XKB_KEYCODE_OFFSET), direction);
        (changed != 0).then(|| self.modifiers())
    }

    pub(crate) fn modifiers(&self) -> Modifiers {
        Modifiers {
            depressed: self.state.serialize_mods(xkb::STATE_MODS_DEPRESSED),
            latched: self.state.serialize_mods(xkb::STATE_MODS_LATCHED),
            locked: self.state.serialize_mods(xkb::STATE_MODS_LOCKED),
            group: self.state.serialize_layout(xkb::STATE_LAYOUT_LOCKED),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_CAPSLOCK: u32 = 58;
    const KEY_A: u32 = 30;

    fn compiled(text: String) -> xkb::Keymap {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_string(
            &context,
            text,
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("the temporary keymap must compile")
    }

    #[test]
    fn every_character_gets_a_stroke_on_a_key_that_holds_its_keysym() {
        let batches = plan_typing("aé한😀");
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].strokes, vec![1, 2, 3, 4]);
        let keymap = compiled(temporary_keymap(&batches[0].keysyms));
        let typed: Vec<char> = batches[0]
            .strokes
            .iter()
            .map(|&evdev| {
                let state = xkb::State::new(&keymap);
                state.key_get_utf32(Keycode::new(evdev + 8))
            })
            .filter_map(char::from_u32)
            .collect();
        assert_eq!(typed, vec!['a', 'é', '한', '😀']);
    }

    #[test]
    fn repeated_characters_reuse_their_key() {
        let batches = plan_typing("abab");
        assert_eq!(batches[0].keysyms.len(), 2);
        assert_eq!(batches[0].strokes, vec![1, 2, 1, 2]);
    }

    #[test]
    fn line_breaks_and_tabs_are_typed_as_keys_and_other_controls_are_dropped() {
        let batches = plan_typing("a\n\t\u{7}\u{0}b");
        let names: Vec<String> = batches[0]
            .keysyms
            .iter()
            .map(|&keysym| xkb::keysym_get_name(keysym))
            .collect();
        assert_eq!(names, vec!["a", "Return", "Tab", "b"]);
    }

    #[test]
    fn long_texts_are_split_into_keymaps_of_bounded_size() {
        let text: String = ('가'..).take(BATCH_KEYS + 5).collect();
        let batches = plan_typing(&text);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].keysyms.len(), BATCH_KEYS);
        assert_eq!(batches[1].keysyms.len(), 5);
        assert_eq!(
            batches[0].strokes.len() + batches[1].strokes.len(),
            BATCH_KEYS + 5
        );
        compiled(temporary_keymap(&batches[0].keysyms));
    }

    #[test]
    fn a_full_batch_still_accepts_characters_it_already_knows() {
        let mut text: String = ('가'..).take(BATCH_KEYS).collect();
        text.push('가');
        assert_eq!(plan_typing(&text).len(), 1);
    }

    #[test]
    fn nothing_to_type_makes_no_batch() {
        assert_eq!(plan_typing(""), Vec::new());
        assert_eq!(plan_typing("\u{7}"), Vec::new());
    }

    #[test]
    fn the_default_keyboard_tracks_depressed_and_locked_modifiers() {
        let mut keyboard = Keyboard::new(None).expect("the us layout must exist");
        assert_eq!(keyboard.press(KEY_A, true), None);
        let shift = keyboard
            .press(KEY_LEFTSHIFT, true)
            .expect("shift changes the modifiers");
        assert_eq!((shift.depressed, shift.locked), (1, 0));
        let released = keyboard
            .press(KEY_LEFTSHIFT, false)
            .expect("releasing shift changes them back");
        assert_eq!(released, Modifiers::default());
        keyboard.press(KEY_CAPSLOCK, true);
        let caps = keyboard
            .press(KEY_CAPSLOCK, false)
            .unwrap_or_else(|| keyboard.modifiers());
        assert_eq!(caps.locked, 2);
    }

    #[test]
    fn a_keymap_from_the_seat_is_kept_when_it_compiles_and_replaced_when_it_does_not() {
        let seat = Keyboard::new(None).expect("the us layout must exist");
        let kept = Keyboard::new(Some(seat.keymap_text().to_owned())).expect("a valid keymap is accepted");
        assert_eq!(kept.keymap_text(), seat.keymap_text());
        let replaced = Keyboard::new(Some("not a keymap".to_owned())).expect("falls back to us");
        assert_eq!(replaced.keymap_text(), seat.keymap_text());
    }
}
