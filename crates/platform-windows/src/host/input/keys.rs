use openremote_media::keymap::{NativeKeys, key, usage};

const VK_HANGUL: u16 = 0x15;
const VK_HANJA: u16 = 0x19;
const VK_PAUSE: u16 = 0x13;
const VK_NUMLOCK: u16 = 0x90;
const PAUSE: u32 = key(0x48);
const NUM_LOCK: u32 = key(0x53);
const V: u32 = key(0x19);
const LOW_BYTE: u32 = 0xff;
const EXTENDED_PREFIX: u32 = 0xe000;

pub(crate) const PASTE_SHORTCUT: [u32; 2] = [usage::LEFT_CONTROL, V];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyStroke {
    Scan { code: u16, extended: bool },
    Virtual { key: u16, scan: u16, extended: bool },
}

pub(crate) fn stroke(usage: u32) -> Option<KeyStroke> {
    let native = NativeKeys::Windows.from_usage(usage);
    match virtual_key(usage) {
        Some((key, extended)) => Some(KeyStroke::Virtual {
            key,
            scan: native.map_or(0, low_byte),
            extended,
        }),
        None => native.and_then(scan),
    }
}

fn virtual_key(usage: u32) -> Option<(u16, bool)> {
    match usage {
        usage::LANG1 => Some((VK_HANGUL, false)),
        usage::LANG2 => Some((VK_HANJA, false)),
        PAUSE => Some((VK_PAUSE, false)),
        NUM_LOCK => Some((VK_NUMLOCK, true)),
        _ => None,
    }
}

fn scan(code: u32) -> Option<KeyStroke> {
    let extended = match code & !LOW_BYTE {
        0 => false,
        EXTENDED_PREFIX => true,
        _ => return None,
    };
    Some(KeyStroke::Scan {
        code: low_byte(code),
        extended,
    })
}

fn low_byte(code: u32) -> u16 {
    u16::try_from(code & LOW_BYTE).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use openremote_media::keymap::consumer;

    use super::*;

    const fn scan(code: u16, extended: bool) -> KeyStroke {
        KeyStroke::Scan { code, extended }
    }

    const fn virtual_key(key: u16, scan: u16, extended: bool) -> KeyStroke {
        KeyStroke::Virtual { key, scan, extended }
    }

    #[test]
    fn hid_usages_become_set_one_scan_codes_with_the_extended_flag() {
        let cases = [
            (key(0x04), scan(0x1e, false)),
            (key(0x28), scan(0x1c, false)),
            (key(0x58), scan(0x1c, true)),
            (key(0x50), scan(0x4b, true)),
            (key(0x46), scan(0x37, true)),
            (usage::LEFT_CONTROL, scan(0x1d, false)),
            (usage::RIGHT_CONTROL, scan(0x1d, true)),
            (usage::RIGHT_ALT, scan(0x38, true)),
            (usage::LEFT_GUI, scan(0x5b, true)),
            (consumer(0xcd), scan(0x22, true)),
        ];
        for (usage, expected) in cases {
            assert_eq!(stroke(usage), Some(expected), "{usage:#x}");
        }
    }

    #[test]
    fn input_source_keys_and_the_e1_prefixed_pair_are_injected_as_virtual_keys() {
        let cases = [
            (usage::LANG1, virtual_key(VK_HANGUL, 0x72, false)),
            (usage::LANG2, virtual_key(VK_HANJA, 0x71, false)),
            (PAUSE, virtual_key(VK_PAUSE, 0x45, false)),
            (NUM_LOCK, virtual_key(VK_NUMLOCK, 0x45, true)),
        ];
        for (usage, expected) in cases {
            assert_eq!(stroke(usage), Some(expected), "{usage:#x}");
        }
    }

    #[test]
    fn usages_without_a_windows_key_are_not_injected() {
        for usage in [key(0x00), key(0x03), key(0xa5), consumer(0x01), 0x0001_0001] {
            assert_eq!(stroke(usage), None, "{usage:#x}");
        }
    }

    #[test]
    fn codes_with_an_unknown_prefix_are_refused() {
        assert_eq!(super::scan(0xe11d), None);
        assert_eq!(super::scan(0x1_0045), None);
        assert_eq!(super::scan(0x45), Some(scan(0x45, false)));
    }

    #[test]
    fn the_paste_shortcut_is_control_and_v() {
        let strokes: Vec<Option<KeyStroke>> = PASTE_SHORTCUT.iter().map(|usage| stroke(*usage)).collect();
        assert_eq!(strokes, [Some(scan(0x1d, false)), Some(scan(0x2f, false))]);
    }
}
