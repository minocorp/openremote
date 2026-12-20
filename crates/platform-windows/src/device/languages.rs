pub(crate) fn split_multi_string(buffer: &[u16]) -> Vec<String> {
    buffer
        .split(|&unit| unit == 0)
        .take_while(|entry| !entry.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn a_double_null_terminated_list_becomes_its_language_names_in_order() {
        let buffer = wide("ko-KR\0en-US\0\0");

        assert_eq!(split_multi_string(&buffer), ["ko-KR", "en-US"]);
    }

    #[test]
    fn nothing_after_the_terminating_empty_entry_is_read() {
        let buffer = wide("fr-FR\0\0garbage\0");

        assert_eq!(split_multi_string(&buffer), ["fr-FR"]);
    }

    #[test]
    fn an_empty_or_unterminated_buffer_is_read_safely() {
        assert_eq!(split_multi_string(&[]), Vec::<String>::new());
        assert_eq!(split_multi_string(&wide("\0\0")), Vec::<String>::new());
        assert_eq!(split_multi_string(&wide("en-US")), ["en-US"]);
    }
}
