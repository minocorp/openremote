use std::collections::BTreeSet;

use super::usage::{LANG1, LANG2, modifier_bit};
use super::*;

const ALL: [NativeKeys; 4] = [
    NativeKeys::Mac,
    NativeKeys::Ipad,
    NativeKeys::Windows,
    NativeKeys::Evdev,
];

fn keys(range: std::ops::RangeInclusive<u32>) -> impl Iterator<Item = u32> {
    range.map(key)
}

fn ansi_104() -> BTreeSet<u32> {
    keys(0x04..=0x31)
        .chain(keys(0x33..=0x63))
        .chain([key(0x65)])
        .chain(keys(0xe0..=0xe7))
        .collect()
}

fn iso_105() -> BTreeSet<u32> {
    let mut layout = ansi_104();
    layout.insert(key(0x64));
    layout
}

fn jis_109() -> BTreeSet<u32> {
    let mut layout = ansi_104();
    layout.extend(keys(0x87..=0x8b));
    layout
}

fn korean() -> BTreeSet<u32> {
    let mut layout = ansi_104();
    layout.extend([LANG1, LANG2]);
    layout
}

fn extended_function_keys() -> BTreeSet<u32> {
    keys(0x68..=0x73).collect()
}

fn media() -> BTreeSet<u32> {
    keys(0x7f..=0x81)
        .chain([consumer(0xb5), consumer(0xb6), consumer(0xb7), consumer(0xcd)])
        .collect()
}

fn everything() -> BTreeSet<u32> {
    [iso_105(), jis_109(), korean(), extended_function_keys(), media()]
        .into_iter()
        .flatten()
        .collect()
}

fn missing(native: NativeKeys, wanted: &BTreeSet<u32>) -> BTreeSet<u32> {
    wanted
        .iter()
        .copied()
        .filter(|&usage| native.from_usage(usage).is_none())
        .collect()
}

#[test]
fn each_table_maps_every_usage_and_every_code_exactly_once() {
    for (name, table) in [
        ("mac", mac::KEYS),
        ("windows", windows::KEYS),
        ("evdev", evdev::KEYS),
    ] {
        let usages: BTreeSet<u32> = table.iter().map(|&(usage, _)| usage).collect();
        let codes: BTreeSet<u32> = table.iter().map(|&(_, code)| code).collect();
        assert_eq!(usages.len(), table.len(), "{name} repeats a usage");
        assert_eq!(codes.len(), table.len(), "{name} repeats a code");
    }
}

#[test]
fn every_native_code_round_trips_through_its_usage() {
    for native in ALL {
        for code in 0..=0xffff {
            if let Some(usage) = native.to_usage(code) {
                assert_eq!(native.from_usage(usage), Some(code), "{native:?} {code:#x}");
            }
        }
    }
}

#[test]
fn every_usage_round_trips_through_its_native_code() {
    for native in ALL {
        for usage in (0..=0xffff).map(key).chain((0..=0xffff).map(consumer)) {
            if let Some(code) = native.from_usage(usage) {
                assert_eq!(native.to_usage(code), Some(usage), "{native:?} {usage:#x}");
            }
        }
    }
}

#[test]
fn windows_and_linux_cover_every_supported_layout_and_media_key() {
    for native in [NativeKeys::Windows, NativeKeys::Evdev] {
        assert_eq!(missing(native, &everything()), BTreeSet::new(), "{native:?}");
    }
}

#[test]
fn ipad_covers_every_keyboard_page_key_of_every_layout() {
    let keyboard_page: BTreeSet<u32> = everything()
        .into_iter()
        .filter(|usage| usage >> 16 == KEYBOARD_PAGE)
        .collect();
    assert_eq!(missing(NativeKeys::Ipad, &keyboard_page), BTreeSet::new());
}

#[test]
fn mac_lacks_only_keys_apple_keyboards_do_not_have() {
    let absent: BTreeSet<u32> = [key(0x46), key(0x47), key(0x48), key(0x88), key(0x8a), key(0x8b)]
        .into_iter()
        .chain(keys(0x70..=0x73))
        .chain([consumer(0xb5), consumer(0xb6), consumer(0xb7), consumer(0xcd)])
        .collect();
    assert_eq!(missing(NativeKeys::Mac, &everything()), absent);
}

#[test]
fn the_same_physical_key_crosses_between_systems() {
    let cases = [
        (NativeKeys::Mac, 0x37, NativeKeys::Windows, 0xe05b),
        (NativeKeys::Mac, 0x3a, NativeKeys::Evdev, 56),
        (NativeKeys::Windows, 0xe01d, NativeKeys::Mac, 0x3e),
        (NativeKeys::Windows, 0xe037, NativeKeys::Evdev, 99),
        (NativeKeys::Windows, 0xe045, NativeKeys::Mac, 0x47),
        (NativeKeys::Windows, 0x45, NativeKeys::Evdev, 119),
        (NativeKeys::Evdev, 103, NativeKeys::Windows, 0xe048),
        (NativeKeys::Evdev, 194, NativeKeys::Windows, 0x76),
        (NativeKeys::Ipad, 0x64, NativeKeys::Mac, 0x0a),
        (NativeKeys::Ipad, 0x29, NativeKeys::Evdev, 1),
        (NativeKeys::Mac, 0x5d, NativeKeys::Windows, 0x7d),
        (NativeKeys::Mac, 0x4a, NativeKeys::Evdev, 113),
    ];
    for (from, code, to, expected) in cases {
        let usage = from.to_usage(code).unwrap();
        assert_eq!(
            to.from_usage(usage),
            Some(expected),
            "{from:?} {code:#x} -> {to:?}"
        );
    }
}

#[test]
fn input_source_keys_are_lang1_and_lang2_on_every_system() {
    let cases = [
        (NativeKeys::Mac, 0x68, LANG1),
        (NativeKeys::Mac, 0x66, LANG2),
        (NativeKeys::Windows, 0x72, LANG1),
        (NativeKeys::Windows, 0x71, LANG2),
        (NativeKeys::Evdev, 122, LANG1),
        (NativeKeys::Evdev, 123, LANG2),
        (NativeKeys::Ipad, 0x90, LANG1),
        (NativeKeys::Ipad, 0x91, LANG2),
    ];
    for (native, code, usage) in cases {
        assert_eq!(native.to_usage(code), Some(usage), "{native:?} {code:#x}");
    }
}

#[test]
fn unknown_codes_and_foreign_pages_map_to_nothing() {
    assert_eq!(NativeKeys::Mac.to_usage(0x3f), None);
    assert_eq!(NativeKeys::Windows.to_usage(0xe0ff), None);
    assert_eq!(NativeKeys::Evdev.to_usage(0), None);
    assert_eq!(NativeKeys::Ipad.to_usage(0x03), None);
    assert_eq!(NativeKeys::Ipad.to_usage(0xe8), None);
    assert_eq!(NativeKeys::Ipad.from_usage(consumer(0xcd)), None);
    assert_eq!(NativeKeys::Mac.from_usage(consumer(0xcd)), None);
}

#[test]
fn modifier_bits_follow_the_hid_order_from_left_control() {
    let bits: Vec<Option<u8>> = (0xdf..=0xe8).map(|usage| modifier_bit(key(usage))).collect();
    assert_eq!(
        bits,
        vec![
            None,
            Some(1),
            Some(2),
            Some(4),
            Some(8),
            Some(16),
            Some(32),
            Some(64),
            Some(128),
            None
        ]
    );
}
