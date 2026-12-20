mod evdev;
mod mac;
mod windows;

pub const KEYBOARD_PAGE: u32 = 0x07;
pub const CONSUMER_PAGE: u32 = 0x0c;

pub const fn key(usage: u32) -> u32 {
    KEYBOARD_PAGE << 16 | usage
}

pub const fn consumer(usage: u32) -> u32 {
    CONSUMER_PAGE << 16 | usage
}

pub mod usage {
    use super::key;

    pub const ESCAPE: u32 = key(0x29);
    pub const CAPS_LOCK: u32 = key(0x39);
    pub const LANG1: u32 = key(0x90);
    pub const LANG2: u32 = key(0x91);
    pub const LEFT_CONTROL: u32 = key(0xe0);
    pub const LEFT_SHIFT: u32 = key(0xe1);
    pub const LEFT_ALT: u32 = key(0xe2);
    pub const LEFT_GUI: u32 = key(0xe3);
    pub const RIGHT_CONTROL: u32 = key(0xe4);
    pub const RIGHT_SHIFT: u32 = key(0xe5);
    pub const RIGHT_ALT: u32 = key(0xe6);
    pub const RIGHT_GUI: u32 = key(0xe7);

    pub const fn modifier_bit(usage: u32) -> Option<u8> {
        if usage >= LEFT_CONTROL && usage <= RIGHT_GUI {
            Some(1 << (usage - LEFT_CONTROL))
        } else {
            None
        }
    }
}

const IPAD_KEYS: std::ops::RangeInclusive<u32> = 0x04..=0xe7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeKeys {
    Mac,
    Ipad,
    Windows,
    Evdev,
}

impl NativeKeys {
    pub fn to_usage(self, code: u32) -> Option<u32> {
        match self {
            Self::Ipad => IPAD_KEYS.contains(&code).then(|| key(code)),
            Self::Mac => usage_of(mac::KEYS, code),
            Self::Windows => usage_of(windows::KEYS, code),
            Self::Evdev => usage_of(evdev::KEYS, code),
        }
    }

    pub fn from_usage(self, usage: u32) -> Option<u32> {
        match self {
            Self::Ipad => {
                let code = usage & 0xffff;
                (usage >> 16 == KEYBOARD_PAGE && IPAD_KEYS.contains(&code)).then_some(code)
            }
            Self::Mac => code_of(mac::KEYS, usage),
            Self::Windows => code_of(windows::KEYS, usage),
            Self::Evdev => code_of(evdev::KEYS, usage),
        }
    }
}

type Table = &'static [(u32, u32)];

fn usage_of(table: Table, code: u32) -> Option<u32> {
    table
        .iter()
        .find(|&&(_, native)| native == code)
        .map(|&(usage, _)| usage)
}

fn code_of(table: Table, usage: u32) -> Option<u32> {
    table
        .iter()
        .find(|&&(hid, _)| hid == usage)
        .map(|&(_, code)| code)
}

#[cfg(test)]
mod tests;
