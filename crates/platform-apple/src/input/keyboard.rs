use objc2_core_graphics::CGEventFlags;

pub(crate) const CAPS_LOCK: u16 = 0x39;
const LEFT_CONTROL_BIT: u64 = 0x0001;
const LEFT_SHIFT_BIT: u64 = 0x0002;
const RIGHT_SHIFT_BIT: u64 = 0x0004;
const LEFT_COMMAND_BIT: u64 = 0x0008;
const RIGHT_COMMAND_BIT: u64 = 0x0010;
const LEFT_OPTION_BIT: u64 = 0x0020;
const RIGHT_OPTION_BIT: u64 = 0x0040;
const RIGHT_CONTROL_BIT: u64 = 0x2000;

const MODIFIERS: [(u16, CGEventFlags, u64); 8] = [
    (0x3b, CGEventFlags::MaskControl, LEFT_CONTROL_BIT),
    (0x3e, CGEventFlags::MaskControl, RIGHT_CONTROL_BIT),
    (0x38, CGEventFlags::MaskShift, LEFT_SHIFT_BIT),
    (0x3c, CGEventFlags::MaskShift, RIGHT_SHIFT_BIT),
    (0x3a, CGEventFlags::MaskAlternate, LEFT_OPTION_BIT),
    (0x3d, CGEventFlags::MaskAlternate, RIGHT_OPTION_BIT),
    (0x37, CGEventFlags::MaskCommand, LEFT_COMMAND_BIT),
    (0x36, CGEventFlags::MaskCommand, RIGHT_COMMAND_BIT),
];
const ARROWS: [u16; 4] = [0x7b, 0x7c, 0x7d, 0x7e];
const FUNCTION_ROW_AND_NAVIGATION: [u16; 26] = [
    0x7a, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6d, 0x67, 0x6f, 0x69, 0x6b, 0x71, 0x6a, 0x40,
    0x4f, 0x50, 0x5a, 0x72, 0x73, 0x74, 0x75, 0x77, 0x79,
];
const KEYPAD: [u16; 18] = [
    0x41, 0x43, 0x45, 0x47, 0x4b, 0x4c, 0x4e, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5b,
    0x5c,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StrokeKind {
    Down { repeat: bool },
    Up,
    Modifier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stroke {
    pub(crate) code: u16,
    pub(crate) kind: StrokeKind,
    pub(crate) flags: CGEventFlags,
}

#[derive(Debug, Default)]
pub(crate) struct Keyboard {
    held: Vec<u16>,
    caps_lock: bool,
}

impl Keyboard {
    pub(crate) fn press(&mut self, code: u16, down: bool) -> Option<Stroke> {
        if code == CAPS_LOCK {
            return down.then(|| {
                self.caps_lock = !self.caps_lock;
                self.stroke(code, StrokeKind::Modifier)
            });
        }
        let was_held = self.held.contains(&code);
        if down && !was_held {
            self.held.push(code);
        } else if !down && was_held {
            self.held.retain(|&held| held != code);
        } else if !down || is_modifier(code) {
            return None;
        }
        let kind = match (is_modifier(code), down) {
            (true, _) => StrokeKind::Modifier,
            (false, true) => StrokeKind::Down { repeat: was_held },
            (false, false) => StrokeKind::Up,
        };
        Some(self.stroke(code, kind))
    }

    pub(crate) fn release_all(&mut self) -> Vec<Stroke> {
        let held: Vec<u16> = self.held.iter().rev().copied().collect();
        held.into_iter()
            .filter_map(|code| self.press(code, false))
            .collect()
    }

    pub(crate) fn modifier_flags(&self) -> CGEventFlags {
        let caps = if self.caps_lock {
            CGEventFlags::MaskAlphaShift
        } else {
            CGEventFlags::empty()
        };
        MODIFIERS
            .iter()
            .filter(|(code, _, _)| self.held.contains(code))
            .fold(caps, |flags, (_, group, device)| {
                flags | *group | CGEventFlags::from_bits_retain(*device)
            })
    }

    fn stroke(&self, code: u16, kind: StrokeKind) -> Stroke {
        Stroke {
            code,
            kind,
            flags: self.modifier_flags() | key_flags(code),
        }
    }
}

fn is_modifier(code: u16) -> bool {
    MODIFIERS.iter().any(|(modifier, _, _)| *modifier == code)
}

fn key_flags(code: u16) -> CGEventFlags {
    if ARROWS.contains(&code) {
        CGEventFlags::MaskNumericPad | CGEventFlags::MaskSecondaryFn
    } else if FUNCTION_ROW_AND_NAVIGATION.contains(&code) {
        CGEventFlags::MaskSecondaryFn
    } else if KEYPAD.contains(&code) {
        CGEventFlags::MaskNumericPad
    } else {
        CGEventFlags::empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u16 = 0x00;
    const LEFT_SHIFT: u16 = 0x38;
    const RIGHT_COMMAND: u16 = 0x36;
    const LEFT_ARROW: u16 = 0x7b;
    const F5: u16 = 0x60;
    const KEYPAD_ONE: u16 = 0x53;

    fn flags(bits: u64) -> CGEventFlags {
        CGEventFlags::from_bits_retain(bits)
    }

    #[test]
    fn a_plain_key_goes_down_and_up_without_flags() {
        let mut keyboard = Keyboard::default();
        assert_eq!(
            keyboard.press(A, true),
            Some(Stroke {
                code: A,
                kind: StrokeKind::Down { repeat: false },
                flags: CGEventFlags::empty()
            })
        );
        assert_eq!(
            keyboard.press(A, false).map(|stroke| stroke.kind),
            Some(StrokeKind::Up)
        );
    }

    #[test]
    fn a_second_down_of_a_held_key_is_an_autorepeat() {
        let mut keyboard = Keyboard::default();
        keyboard.press(A, true);
        assert_eq!(
            keyboard.press(A, true).map(|stroke| stroke.kind),
            Some(StrokeKind::Down { repeat: true })
        );
    }

    #[test]
    fn releasing_a_key_that_is_not_held_does_nothing() {
        let mut keyboard = Keyboard::default();
        assert_eq!(keyboard.press(A, false), None);
        assert_eq!(keyboard.press(LEFT_SHIFT, false), None);
    }

    #[test]
    fn modifiers_change_flags_with_their_side_bits() {
        let mut keyboard = Keyboard::default();
        let shift = keyboard.press(LEFT_SHIFT, true).unwrap();
        assert_eq!(shift.kind, StrokeKind::Modifier);
        assert_eq!(shift.flags, CGEventFlags::MaskShift | flags(0x2));
        let command = keyboard.press(RIGHT_COMMAND, true).unwrap();
        assert_eq!(
            command.flags,
            CGEventFlags::MaskShift | CGEventFlags::MaskCommand | flags(0x2 | 0x10)
        );
        let a = keyboard.press(A, true).unwrap();
        assert_eq!(a.flags, command.flags);
        let released = keyboard.press(LEFT_SHIFT, false).unwrap();
        assert_eq!(released.flags, CGEventFlags::MaskCommand | flags(0x10));
    }

    #[test]
    fn a_repeated_modifier_down_sends_nothing() {
        let mut keyboard = Keyboard::default();
        keyboard.press(LEFT_SHIFT, true);
        assert_eq!(keyboard.press(LEFT_SHIFT, true), None);
    }

    #[test]
    fn caps_lock_toggles_on_each_press_and_ignores_release() {
        let mut keyboard = Keyboard::default();
        let on = keyboard.press(CAPS_LOCK, true).unwrap();
        assert_eq!(
            (on.kind, on.flags),
            (StrokeKind::Modifier, CGEventFlags::MaskAlphaShift)
        );
        assert_eq!(keyboard.press(CAPS_LOCK, false), None);
        assert_eq!(
            keyboard.press(A, true).unwrap().flags,
            CGEventFlags::MaskAlphaShift
        );
        let off = keyboard.press(CAPS_LOCK, true).unwrap();
        assert_eq!(off.flags, CGEventFlags::empty());
    }

    #[test]
    fn arrows_function_keys_and_keypad_carry_the_flags_hardware_sets() {
        let mut keyboard = Keyboard::default();
        let cases = [
            (
                LEFT_ARROW,
                CGEventFlags::MaskNumericPad | CGEventFlags::MaskSecondaryFn,
            ),
            (F5, CGEventFlags::MaskSecondaryFn),
            (KEYPAD_ONE, CGEventFlags::MaskNumericPad),
        ];
        for (code, expected) in cases {
            assert_eq!(keyboard.press(code, true).unwrap().flags, expected, "{code:#x}");
        }
    }

    #[test]
    fn release_all_lets_go_of_everything_in_reverse_order() {
        let mut keyboard = Keyboard::default();
        keyboard.press(LEFT_SHIFT, true);
        keyboard.press(A, true);
        keyboard.press(CAPS_LOCK, true);
        let released = keyboard.release_all();
        assert_eq!(
            released
                .iter()
                .map(|stroke| (stroke.code, stroke.kind))
                .collect::<Vec<_>>(),
            [(A, StrokeKind::Up), (LEFT_SHIFT, StrokeKind::Modifier)]
        );
        assert_eq!(released[1].flags, CGEventFlags::MaskAlphaShift);
        assert_eq!(keyboard.release_all(), []);
    }
}
