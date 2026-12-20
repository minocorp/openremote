use openremote_media::keymap::key;

const ENTER: u32 = key(0x28);
const TAB: u32 = key(0x2b);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextStroke {
    Unit(u16),
    Key(u32),
}

pub(crate) fn text_strokes(text: &str) -> Vec<TextStroke> {
    let mut strokes = Vec::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\r' => {
                chars.next_if_eq(&'\n');
                strokes.push(TextStroke::Key(ENTER));
            }
            '\n' => strokes.push(TextStroke::Key(ENTER)),
            '\t' => strokes.push(TextStroke::Key(TAB)),
            other => strokes.extend(
                other
                    .encode_utf16(&mut [0; 2])
                    .iter()
                    .map(|unit| TextStroke::Unit(*unit)),
            ),
        }
    }
    strokes
}

#[cfg(test)]
mod tests {
    use super::*;

    use TextStroke::{Key, Unit};

    #[test]
    fn text_becomes_utf16_units_with_line_breaks_and_tabs_as_keys() {
        let cases: [(&str, Vec<TextStroke>); 6] = [
            ("", vec![]),
            ("Hi", vec![Unit(0x48), Unit(0x69)]),
            ("한글", vec![Unit(0xd55c), Unit(0xae00)]),
            ("😀", vec![Unit(0xd83d), Unit(0xde00)]),
            (
                "a\r\nb\nc\rd",
                vec![
                    Unit(0x61),
                    Key(ENTER),
                    Unit(0x62),
                    Key(ENTER),
                    Unit(0x63),
                    Key(ENTER),
                    Unit(0x64),
                ],
            ),
            ("\t\r\r\n", vec![Key(TAB), Key(ENTER), Key(ENTER)]),
        ];
        for (text, expected) in cases {
            assert_eq!(text_strokes(text), expected, "{text:?}");
        }
    }

    #[test]
    fn the_keys_used_for_line_breaks_and_tabs_are_enter_and_tab() {
        assert_eq!(
            crate::host::input::keys::stroke(ENTER),
            Some(crate::host::input::keys::KeyStroke::Scan {
                code: 0x1c,
                extended: false
            })
        );
        assert_eq!(
            crate::host::input::keys::stroke(TAB),
            Some(crate::host::input::keys::KeyStroke::Scan {
                code: 0x0f,
                extended: false
            })
        );
    }
}
