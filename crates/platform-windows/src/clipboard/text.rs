use super::little_endian::utf16_units;

pub(crate) fn encode(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

pub(crate) fn decode(bytes: &[u8]) -> String {
    let units: Vec<u16> = utf16_units(bytes).take_while(|&unit| unit != 0).collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_becomes_nul_terminated_utf16() {
        assert_eq!(encode("Hi"), [b'H', 0, b'i', 0, 0, 0]);
        assert_eq!(encode(""), [0, 0]);
    }

    #[test]
    fn text_round_trips_through_utf16() {
        for text in ["hello", "안녕하세요", "emoji 🎉 and\r\nnew lines", ""] {
            assert_eq!(decode(&encode(text)), text);
        }
    }

    #[test]
    fn decoding_stops_at_the_first_nul_and_ignores_padding() {
        let mut bytes = encode("Mac mini");
        bytes.extend_from_slice(&[b'x', 0, 0xff]);
        assert_eq!(decode(&bytes), "Mac mini");
    }

    #[test]
    fn text_without_a_terminator_is_read_to_the_end() {
        assert_eq!(decode(&[b'o', 0, b'k', 0]), "ok");
    }
}
