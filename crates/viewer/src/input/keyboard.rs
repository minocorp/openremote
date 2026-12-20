use openremote_media::keymap::{NativeKeys, usage};
use openremote_proto::wire;

use crate::host::KeyboardPrefs;

const CONTROL: u8 = 0x11;
const ALT: u8 = 0x44;
const GUI: u8 = 0x88;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyOutcome {
    Send(Vec<wire::Key>),
    Escape,
    Ignore,
}

#[derive(Debug)]
pub(crate) struct Keyboard {
    native: NativeKeys,
    prefs: KeyboardPrefs,
    local: u8,
    remote: u8,
    escaping: bool,
}

impl Keyboard {
    pub(crate) fn new(native: NativeKeys, prefs: KeyboardPrefs) -> Self {
        Self {
            native,
            prefs,
            local: 0,
            remote: 0,
            escaping: false,
        }
    }

    pub(crate) fn set_prefs(&mut self, prefs: KeyboardPrefs) {
        self.prefs = prefs;
    }

    pub(crate) fn key(&mut self, code: u32, down: bool) -> KeyOutcome {
        let Some(local) = self.native.to_usage(code) else {
            return KeyOutcome::Ignore;
        };
        if let Some(bit) = usage::modifier_bit(local) {
            self.local = if down { self.local | bit } else { self.local & !bit };
        }
        if local == usage::ESCAPE {
            if down && self.escape_held() {
                self.escaping = true;
                return KeyOutcome::Escape;
            }
            if !down && std::mem::take(&mut self.escaping) {
                return KeyOutcome::Ignore;
            }
        }
        let remote = self.remap(local);
        let toggles = local == usage::CAPS_LOCK && self.native == NativeKeys::Mac;
        let presses = if toggles { vec![true, false] } else { vec![down] };
        KeyOutcome::Send(presses.into_iter().map(|down| self.press(remote, down)).collect())
    }

    pub(crate) fn release_remote(&mut self) {
        self.remote = 0;
    }

    pub(crate) fn reset(&mut self) {
        self.local = 0;
        self.remote = 0;
        self.escaping = false;
    }

    fn escape_held(&self) -> bool {
        self.local & CONTROL != 0 && self.local & ALT != 0 && self.local & GUI != 0
    }

    fn remap(&self, local: u32) -> u32 {
        match local {
            usage::LEFT_GUI if self.prefs.swap_command_control => usage::LEFT_CONTROL,
            usage::LEFT_CONTROL if self.prefs.swap_command_control => usage::LEFT_GUI,
            usage::RIGHT_GUI if self.prefs.swap_command_control => usage::RIGHT_CONTROL,
            usage::RIGHT_CONTROL if self.prefs.swap_command_control => usage::RIGHT_GUI,
            usage::CAPS_LOCK if self.prefs.caps_lock_switches_input => usage::LANG1,
            other => other,
        }
    }

    fn press(&mut self, remote: u32, down: bool) -> wire::Key {
        if let Some(bit) = usage::modifier_bit(remote) {
            self.remote = if down {
                self.remote | bit
            } else {
                self.remote & !bit
            };
        }
        wire::Key {
            usage: remote,
            down,
            held_modifiers: u32::from(self.remote),
        }
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::keymap::key;

    use super::*;

    const MAC_COMMAND: u32 = 0x37;
    const MAC_CONTROL: u32 = 0x3b;
    const MAC_OPTION: u32 = 0x3a;
    const MAC_CAPS: u32 = 0x39;
    const MAC_ESCAPE: u32 = 0x35;
    const MAC_C: u32 = 0x08;
    const WIN_CONTROL: u32 = 0x1d;
    const WIN_ALT: u32 = 0x38;
    const WIN_RIGHT_CONTROL: u32 = 0xe01d;
    const WIN_LEFT_WIN: u32 = 0xe05b;
    const WIN_ESCAPE: u32 = 0x01;
    const WIN_CAPS: u32 = 0x3a;

    fn prefs(swap: bool, caps: bool) -> KeyboardPrefs {
        KeyboardPrefs {
            swap_command_control: swap,
            caps_lock_switches_input: caps,
        }
    }

    fn sent(outcome: KeyOutcome) -> Vec<(u32, bool, u32)> {
        match outcome {
            KeyOutcome::Send(keys) => keys
                .into_iter()
                .map(|key| (key.usage, key.down, key.held_modifiers))
                .collect(),
            other => panic!("expected keys, got {other:?}"),
        }
    }

    #[test]
    fn command_c_on_a_mac_becomes_control_c_on_a_pc_host() {
        let mut keyboard = Keyboard::new(NativeKeys::Mac, prefs(true, false));
        assert_eq!(
            sent(keyboard.key(MAC_COMMAND, true)),
            [(usage::LEFT_CONTROL, true, 0x01)]
        );
        assert_eq!(sent(keyboard.key(MAC_C, true)), [(key(0x06), true, 0x01)]);
        assert_eq!(sent(keyboard.key(MAC_C, false)), [(key(0x06), false, 0x01)]);
        assert_eq!(
            sent(keyboard.key(MAC_COMMAND, false)),
            [(usage::LEFT_CONTROL, false, 0)]
        );
        assert_eq!(
            sent(keyboard.key(MAC_CONTROL, true)),
            [(usage::LEFT_GUI, true, 0x08)]
        );
    }

    #[test]
    fn right_side_modifiers_swap_with_their_right_side_partners() {
        let mut keyboard = Keyboard::new(NativeKeys::Windows, prefs(true, false));
        assert_eq!(
            sent(keyboard.key(WIN_RIGHT_CONTROL, true)),
            [(usage::RIGHT_GUI, true, 0x80)]
        );
        assert_eq!(
            sent(keyboard.key(WIN_LEFT_WIN, true)),
            [(usage::LEFT_CONTROL, true, 0x81)]
        );
    }

    #[test]
    fn without_the_swap_modifiers_pass_through() {
        let mut keyboard = Keyboard::new(NativeKeys::Mac, prefs(false, false));
        assert_eq!(
            sent(keyboard.key(MAC_COMMAND, true)),
            [(usage::LEFT_GUI, true, 0x08)]
        );
    }

    #[test]
    fn caps_lock_can_switch_the_input_source_instead() {
        let mut keyboard = Keyboard::new(NativeKeys::Windows, prefs(false, true));
        assert_eq!(sent(keyboard.key(WIN_CAPS, true)), [(usage::LANG1, true, 0)]);
        assert_eq!(sent(keyboard.key(WIN_CAPS, false)), [(usage::LANG1, false, 0)]);
    }

    #[test]
    fn each_mac_caps_lock_edge_is_sent_as_a_whole_tap() {
        let mut keyboard = Keyboard::new(NativeKeys::Mac, prefs(false, false));
        let tap = [(usage::CAPS_LOCK, true, 0), (usage::CAPS_LOCK, false, 0)];
        assert_eq!(sent(keyboard.key(MAC_CAPS, true)), tap);
        assert_eq!(sent(keyboard.key(MAC_CAPS, false)), tap);
        let mut switching = Keyboard::new(NativeKeys::Mac, prefs(false, true));
        assert_eq!(
            sent(switching.key(MAC_CAPS, true)),
            [(usage::LANG1, true, 0), (usage::LANG1, false, 0)]
        );
    }

    #[test]
    fn control_option_command_escape_stays_local() {
        let mut keyboard = Keyboard::new(NativeKeys::Mac, prefs(true, false));
        for code in [MAC_CONTROL, MAC_OPTION, MAC_COMMAND] {
            keyboard.key(code, true);
        }
        assert_eq!(keyboard.key(MAC_ESCAPE, true), KeyOutcome::Escape);
        assert_eq!(keyboard.key(MAC_ESCAPE, false), KeyOutcome::Ignore);
        keyboard.key(MAC_COMMAND, false);
        assert_eq!(
            sent(keyboard.key(MAC_ESCAPE, true)),
            [(usage::ESCAPE, true, 0x0c)]
        );
    }

    #[test]
    fn control_alt_windows_escape_stays_local_on_a_pc_even_with_the_swap() {
        let mut keyboard = Keyboard::new(NativeKeys::Windows, prefs(true, false));
        for code in [WIN_CONTROL, WIN_ALT, WIN_LEFT_WIN] {
            keyboard.key(code, true);
        }
        assert_eq!(keyboard.key(WIN_ESCAPE, true), KeyOutcome::Escape);
    }

    #[test]
    fn escape_alone_reaches_the_host() {
        let mut keyboard = Keyboard::new(NativeKeys::Windows, prefs(false, false));
        keyboard.key(WIN_CONTROL, true);
        assert_eq!(
            sent(keyboard.key(WIN_ESCAPE, true)),
            [(usage::ESCAPE, true, 0x01)]
        );
    }

    #[test]
    fn unknown_codes_are_ignored() {
        let mut keyboard = Keyboard::new(NativeKeys::Evdev, prefs(false, false));
        assert_eq!(keyboard.key(0, true), KeyOutcome::Ignore);
    }

    #[test]
    fn a_reset_forgets_modifiers_held_on_both_sides() {
        let mut keyboard = Keyboard::new(NativeKeys::Windows, prefs(false, false));
        for code in [WIN_CONTROL, WIN_ALT, WIN_LEFT_WIN] {
            keyboard.key(code, true);
        }
        keyboard.reset();
        assert_eq!(sent(keyboard.key(WIN_ESCAPE, true)), [(usage::ESCAPE, true, 0)]);
    }

    #[test]
    fn releasing_the_host_keeps_track_of_what_is_still_held_here() {
        let mut keyboard = Keyboard::new(NativeKeys::Windows, prefs(false, false));
        for code in [WIN_CONTROL, WIN_ALT, WIN_LEFT_WIN] {
            keyboard.key(code, true);
        }
        keyboard.release_remote();
        assert_eq!(sent(keyboard.key(0x1e, true)), [(key(0x04), true, 0)]);
        assert_eq!(keyboard.key(WIN_ESCAPE, true), KeyOutcome::Escape);
    }
}
