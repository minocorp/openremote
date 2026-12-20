use std::collections::HashMap;

use xkbcommon::xkb::{self, Keycode, Keysym};

const XKB_KEYCODE_OFFSET: u32 = 8;
const LAYOUT: xkb::LayoutIndex = 0;
const MAX_ALTERNATIVES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stroke {
    pub(super) modifiers: Vec<u32>,
    pub(super) key: u32,
}

impl Stroke {
    pub(super) fn events(&self) -> Vec<(u32, bool)> {
        let mut events: Vec<(u32, bool)> = self.modifiers.iter().map(|&code| (code, true)).collect();
        events.push((self.key, true));
        events.push((self.key, false));
        events.extend(self.modifiers.iter().rev().map(|&code| (code, false)));
        events
    }
}

#[derive(Debug, Default)]
pub(super) struct Typist {
    strokes: HashMap<u32, Stroke>,
}

impl Typist {
    pub(super) fn from_keymap_text(text: &str) -> Option<Self> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_string(
            &context,
            text.to_owned(),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )?;
        Some(Self::from_keymap(&keymap))
    }

    fn from_keymap(keymap: &xkb::Keymap) -> Self {
        let modifier_keys = modifier_keys(keymap);
        let mut strokes: HashMap<u32, Stroke> = HashMap::new();
        for raw in keymap.min_keycode().raw()..=keymap.max_keycode().raw() {
            let Some(key) = raw.checked_sub(XKB_KEYCODE_OFFSET) else {
                continue;
            };
            let keycode = Keycode::new(raw);
            for level in 0..keymap.num_levels_for_key(keycode, LAYOUT) {
                let &[keysym] = keymap.key_get_syms_by_level(keycode, LAYOUT, level) else {
                    continue;
                };
                let Some(modifiers) = modifiers_for(keymap, keycode, level, &modifier_keys) else {
                    continue;
                };
                let cheaper = strokes
                    .get(&keysym.raw())
                    .is_none_or(|known| modifiers.len() < known.modifiers.len());
                if cheaper {
                    strokes.insert(keysym.raw(), Stroke { modifiers, key });
                }
            }
        }
        Self { strokes }
    }

    pub(super) fn plan(&self, text: &str) -> Option<Vec<Stroke>> {
        text.chars()
            .map(|character| self.strokes.get(&keysym_of(character)?).cloned())
            .collect()
    }
}

fn keysym_of(character: char) -> Option<u32> {
    match character {
        '\n' => Some(Keysym::Return.raw()),
        '\t' => Some(Keysym::Tab.raw()),
        control if control.is_control() => None,
        other => Some(xkb::utf32_to_keysym(u32::from(other)).raw()).filter(|&raw| raw != 0),
    }
}

fn modifier_keys(keymap: &xkb::Keymap) -> Vec<(xkb::ModMask, u32)> {
    let mut found: Vec<(xkb::ModMask, u32)> = Vec::new();
    for raw in keymap.min_keycode().raw()..=keymap.max_keycode().raw() {
        let Some(key) = raw.checked_sub(XKB_KEYCODE_OFFSET) else {
            continue;
        };
        let mut state = xkb::State::new(keymap);
        state.update_key(Keycode::new(raw), xkb::KeyDirection::Down);
        let mask = state.serialize_mods(xkb::STATE_MODS_DEPRESSED);
        if mask.is_power_of_two() && found.iter().all(|&(known, _)| known != mask) {
            found.push((mask, key));
        }
    }
    found
}

fn modifiers_for(
    keymap: &xkb::Keymap,
    keycode: Keycode,
    level: xkb::LevelIndex,
    modifier_keys: &[(xkb::ModMask, u32)],
) -> Option<Vec<u32>> {
    let mut masks = [0; MAX_ALTERNATIVES];
    let count = keymap
        .key_get_mods_for_level(keycode, LAYOUT, level, &mut masks)
        .min(MAX_ALTERNATIVES);
    masks[..count]
        .iter()
        .find_map(|&mask| held_by(mask, modifier_keys))
}

fn held_by(mask: xkb::ModMask, modifier_keys: &[(xkb::ModMask, u32)]) -> Option<Vec<u32>> {
    (0..xkb::ModMask::BITS)
        .map(|bit| 1 << bit)
        .filter(|bit| mask & bit != 0)
        .map(|bit| {
            modifier_keys
                .iter()
                .find(|&&(known, _)| known == bit)
                .map(|&(_, key)| key)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_Q: u32 = 16;
    const KEY_A: u32 = 30;
    const KEY_LEFT_SHIFT: u32 = 42;
    const KEY_RIGHT_ALT: u32 = 100;
    const KEY_ENTER: u32 = 28;
    const KEY_TAB: u32 = 15;
    const KEY_Z: u32 = 44;

    const KEYMAP: &str = r#"xkb_keymap {
  xkb_keycodes "test" {
    minimum = 8;
    maximum = 255;
    <AD01> = 24;
    <AC01> = 38;
    <AB01> = 52;
    <RTRN> = 36;
    <TAB> = 23;
    <LFSH> = 50;
    <RALT> = 108;
    <RSFT> = 62;
  };
  xkb_types "test" {
    virtual_modifiers NumLock;
    type "ONE_LEVEL" {
      modifiers = none;
      map[none] = Level1;
    };
    type "ALPHABETIC" {
      modifiers = Shift + Lock;
      map[Shift] = Level2;
      map[Lock] = Level2;
    };
    type "FOUR_LEVEL" {
      modifiers = Shift + Mod5;
      map[Shift] = Level2;
      map[Mod5] = Level3;
      map[Shift + Mod5] = Level4;
    };
  };
  xkb_compat "test" {
    interpret Shift_L {
      action = SetMods(modifiers = Shift);
    };
    interpret Shift_R {
      action = SetMods(modifiers = Shift);
    };
    interpret ISO_Level3_Shift {
      action = SetMods(modifiers = Mod5);
    };
  };
  xkb_symbols "test" {
    key <AD01> { type = "FOUR_LEVEL", [ q, Q, at, U00E9 ] };
    key <AC01> { type = "ALPHABETIC", [ a, A ] };
    key <AB01> { type = "ALPHABETIC", [ z, Z ] };
    key <RTRN> { type = "ONE_LEVEL", [ Return ] };
    key <TAB> { type = "ONE_LEVEL", [ Tab ] };
    key <LFSH> { type = "ONE_LEVEL", [ Shift_L ] };
    key <RSFT> { type = "ONE_LEVEL", [ Shift_R ] };
    key <RALT> { type = "ONE_LEVEL", [ ISO_Level3_Shift ] };
    modifier_map Shift { <LFSH>, <RSFT> };
    modifier_map Mod5 { <RALT> };
  };
};
"#;

    fn typist() -> Typist {
        Typist::from_keymap_text(KEYMAP).expect("the test keymap must compile")
    }

    fn stroke(modifiers: &[u32], key: u32) -> Stroke {
        Stroke {
            modifiers: modifiers.to_vec(),
            key,
        }
    }

    #[test]
    fn a_plain_letter_is_one_key_without_modifiers() {
        assert_eq!(typist().plan("a"), Some(vec![stroke(&[], KEY_A)]));
    }

    #[test]
    fn an_upper_case_letter_holds_the_lowest_shift_key() {
        assert_eq!(typist().plan("A"), Some(vec![stroke(&[KEY_LEFT_SHIFT], KEY_A)]));
    }

    #[test]
    fn a_character_on_a_third_level_holds_the_level_three_key() {
        assert_eq!(typist().plan("@"), Some(vec![stroke(&[KEY_RIGHT_ALT], KEY_Q)]));
    }

    #[test]
    fn a_character_on_a_fourth_level_holds_both_modifiers() {
        assert_eq!(
            typist().plan("\u{e9}"),
            Some(vec![stroke(&[KEY_LEFT_SHIFT, KEY_RIGHT_ALT], KEY_Q)])
        );
    }

    #[test]
    fn line_breaks_and_tabs_are_typed_as_keys() {
        assert_eq!(
            typist().plan("\n\t"),
            Some(vec![stroke(&[], KEY_ENTER), stroke(&[], KEY_TAB)])
        );
    }

    #[test]
    fn a_text_is_planned_character_by_character_in_order() {
        assert_eq!(
            typist().plan("zAq"),
            Some(vec![
                stroke(&[], KEY_Z),
                stroke(&[KEY_LEFT_SHIFT], KEY_A),
                stroke(&[], KEY_Q)
            ])
        );
    }

    #[test]
    fn one_character_missing_from_the_keymap_rejects_the_whole_text() {
        assert_eq!(typist().plan("abc"), None);
        assert_eq!(typist().plan("a\u{d55c}"), None);
        assert_eq!(typist().plan("a\u{7}"), None);
    }

    #[test]
    fn an_empty_text_needs_no_strokes() {
        assert_eq!(typist().plan(""), Some(Vec::new()));
    }

    #[test]
    fn modifiers_are_pressed_before_the_key_and_released_after_it() {
        let stroke = stroke(&[KEY_LEFT_SHIFT, KEY_RIGHT_ALT], KEY_Q);
        assert_eq!(
            stroke.events(),
            vec![
                (KEY_LEFT_SHIFT, true),
                (KEY_RIGHT_ALT, true),
                (KEY_Q, true),
                (KEY_Q, false),
                (KEY_RIGHT_ALT, false),
                (KEY_LEFT_SHIFT, false),
            ]
        );
    }

    #[test]
    fn a_keymap_that_does_not_compile_gives_no_typist() {
        assert!(Typist::from_keymap_text("not a keymap").is_none());
    }
}
