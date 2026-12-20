const LETTER_ROWS: [(&str, u16); 3] = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)];
const DIGITS: &str = "1234567890";
const DIGITS_FIRST_CODE: u16 = 2;
const SHIFTED_DIGITS: &str = "!@#$%^&*()";
const SYMBOLS: [(char, char, u16); 11] = [
    ('-', '_', 12),
    ('=', '+', 13),
    ('[', '{', 26),
    (']', '}', 27),
    (';', ':', 39),
    ('\'', '"', 40),
    ('`', '~', 41),
    ('\\', '|', 43),
    (',', '<', 51),
    ('.', '>', 52),
    ('/', '?', 53),
];
const KEY_TAB: u16 = 15;
const KEY_ENTER: u16 = 28;
const KEY_SPACE: u16 = 57;
pub(crate) const KEY_LEFT_SHIFT: u16 = 42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stroke {
    pub(crate) code: u16,
    pub(crate) shift: bool,
}

pub(crate) fn stroke(character: char) -> Option<Stroke> {
    let plain = |code| Some(Stroke { code, shift: false });
    let shifted = |code| Some(Stroke { code, shift: true });
    match character {
        ' ' => return plain(KEY_SPACE),
        '\n' => return plain(KEY_ENTER),
        '\t' => return plain(KEY_TAB),
        _ => {}
    }
    if let Some(index) = DIGITS.find(character) {
        return plain(DIGITS_FIRST_CODE + u16::try_from(index).ok()?);
    }
    if let Some(index) = SHIFTED_DIGITS.find(character) {
        return shifted(DIGITS_FIRST_CODE + u16::try_from(index).ok()?);
    }
    if let Some(&(_, _, code)) = SYMBOLS.iter().find(|symbol| symbol.0 == character) {
        return plain(code);
    }
    if let Some(&(_, _, code)) = SYMBOLS.iter().find(|symbol| symbol.1 == character) {
        return shifted(code);
    }
    let lower = character.to_ascii_lowercase();
    LETTER_ROWS.iter().find_map(|(row, first)| {
        let index = u16::try_from(row.find(lower)?).ok()?;
        Some(Stroke {
            code: first + index,
            shift: character.is_ascii_uppercase(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_punctuation_follow_the_us_layout() {
        let cases = [
            ('a', 30, false),
            ('A', 30, true),
            ('q', 16, false),
            ('z', 44, false),
            ('M', 50, true),
            ('1', 2, false),
            ('0', 11, false),
            ('!', 2, true),
            (')', 11, true),
            ('-', 12, false),
            ('_', 12, true),
            ('/', 53, false),
            ('?', 53, true),
            ('\\', 43, false),
            ('|', 43, true),
            ('`', 41, false),
            ('~', 41, true),
            (' ', 57, false),
            ('\n', 28, false),
            ('\t', 15, false),
        ];
        for (character, code, shift) in cases {
            assert_eq!(stroke(character), Some(Stroke { code, shift }), "{character:?}");
        }
    }

    #[test]
    fn every_printable_ascii_character_has_its_own_stroke() {
        let mut seen = Vec::new();
        for byte in 0x20_u8..=0x7e {
            let found = stroke(char::from(byte)).unwrap_or_else(|| panic!("{byte:#x} has no stroke"));
            assert!(!seen.contains(&found), "{byte:#x} repeats a stroke");
            seen.push(found);
        }
    }

    #[test]
    fn characters_outside_the_us_layout_cannot_be_typed() {
        for character in ['é', '한', '日', '€', '\r', '\u{0}', '😀'] {
            assert_eq!(stroke(character), None, "{character:?}");
        }
    }
}
