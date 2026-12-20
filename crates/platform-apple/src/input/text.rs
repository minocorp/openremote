const MAX_UNITS_PER_EVENT: usize = 20;

pub(crate) fn unicode_chunks(text: &str) -> Option<Vec<Vec<u16>>> {
    if text.chars().any(char::is_control) {
        return None;
    }
    let mut chunks: Vec<Vec<u16>> = Vec::new();
    let mut buffer = [0u16; 2];
    for character in text.chars() {
        let units = character.encode_utf16(&mut buffer);
        match chunks.last_mut() {
            Some(chunk) if chunk.len() + units.len() <= MAX_UNITS_PER_EVENT => chunk.extend_from_slice(units),
            _ => chunks.push(units.to_vec()),
        }
    }
    Some(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_fits_in_one_event() {
        assert_eq!(
            unicode_chunks("안녕 hi"),
            Some(vec!["안녕 hi".encode_utf16().collect()])
        );
    }

    #[test]
    fn long_text_is_split_into_events_of_at_most_twenty_units() {
        let text = "a".repeat(45);
        let chunks = unicode_chunks(&text).unwrap();
        assert_eq!(chunks.iter().map(Vec::len).collect::<Vec<_>>(), [20, 20, 5]);
    }

    #[test]
    fn surrogate_pairs_are_never_split_across_events() {
        let text = format!("{}😀", "a".repeat(19));
        let chunks = unicode_chunks(&text).unwrap();
        assert_eq!(chunks.iter().map(Vec::len).collect::<Vec<_>>(), [19, 2]);
    }

    #[test]
    fn control_characters_cannot_be_typed_as_text() {
        for text in ["line\nbreak", "tab\there", "\u{7}"] {
            assert_eq!(unicode_chunks(text), None, "{text:?}");
        }
    }

    #[test]
    fn empty_text_types_nothing() {
        assert_eq!(unicode_chunks(""), Some(Vec::new()));
    }
}
