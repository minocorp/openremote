use openremote_media::keymap::{NativeKeys, key, usage};
use openremote_media::{InputPolicy, MouseButton, RepeatPolicy};

const XKB_KEYCODE_OFFSET: u32 = 8;
const KEY_V: u32 = key(0x19);

pub(crate) fn evdev_key(usage: u32) -> Option<u32> {
    NativeKeys::Evdev.from_usage(usage)
}

pub(crate) fn xkb_keycode(usage: u32) -> Option<u32> {
    evdev_key(usage).map(|code| code + XKB_KEYCODE_OFFSET)
}

pub(crate) const fn evdev_button(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => 0x110,
        MouseButton::Right => 0x111,
        MouseButton::Middle => 0x112,
        MouseButton::Back => 0x113,
        MouseButton::Forward => 0x114,
    }
}

pub(crate) const fn x11_button(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Middle => 2,
        MouseButton::Right => 3,
        MouseButton::Back => 8,
        MouseButton::Forward => 9,
    }
}

pub(crate) fn os_repeat_policy() -> InputPolicy {
    InputPolicy {
        repeat: RepeatPolicy::OsGenerates,
        paste_shortcut: vec![usage::LEFT_CONTROL, KEY_V],
    }
}

#[derive(Debug, Default)]
pub(crate) struct HeldKeys {
    keys: Vec<u32>,
    buttons: Vec<MouseButton>,
}

impl HeldKeys {
    pub(crate) fn key(&mut self, usage: u32, down: bool) {
        self.keys.retain(|&held| held != usage);
        if down {
            self.keys.push(usage);
        }
    }

    pub(crate) fn button(&mut self, button: MouseButton, down: bool) {
        self.buttons.retain(|&held| held != button);
        if down {
            self.buttons.push(button);
        }
    }

    pub(crate) fn take(&mut self) -> (Vec<u32>, Vec<MouseButton>) {
        (std::mem::take(&mut self.keys), std::mem::take(&mut self.buttons))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hid_usages_become_evdev_codes_and_xkb_keycodes() {
        let cases = [
            (key(0x04), 30),
            (usage::ESCAPE, 1),
            (usage::LANG1, 122),
            (usage::LANG2, 123),
            (usage::LEFT_CONTROL, 29),
            (usage::RIGHT_GUI, 126),
        ];
        for (hid, evdev) in cases {
            assert_eq!(evdev_key(hid), Some(evdev), "{hid:#x}");
            assert_eq!(xkb_keycode(hid), Some(evdev + 8), "{hid:#x}");
        }
        assert_eq!(evdev_key(key(0x03)), None);
    }

    #[test]
    fn buttons_map_to_evdev_and_x11_numbers() {
        let cases = [
            (MouseButton::Left, 0x110, 1),
            (MouseButton::Right, 0x111, 3),
            (MouseButton::Middle, 0x112, 2),
            (MouseButton::Back, 0x113, 8),
            (MouseButton::Forward, 0x114, 9),
        ];
        for (button, evdev, x11) in cases {
            assert_eq!(evdev_button(button), evdev);
            assert_eq!(x11_button(button), x11);
        }
    }

    #[test]
    fn linux_hosts_let_the_os_repeat_and_paste_with_control_v() {
        let policy = os_repeat_policy();
        assert_eq!(policy.repeat, RepeatPolicy::OsGenerates);
        assert_eq!(policy.paste_shortcut, vec![usage::LEFT_CONTROL, key(0x19)]);
    }

    #[test]
    fn held_keys_remember_what_must_be_released() {
        let mut held = HeldKeys::default();
        held.key(usage::LEFT_SHIFT, true);
        held.key(key(0x04), true);
        held.key(key(0x04), true);
        held.key(usage::LEFT_SHIFT, false);
        held.button(MouseButton::Left, true);
        held.button(MouseButton::Right, true);
        held.button(MouseButton::Left, false);
        assert_eq!(held.take(), (vec![key(0x04)], vec![MouseButton::Right]));
        assert_eq!(held.take(), (vec![], vec![]));
    }
}
