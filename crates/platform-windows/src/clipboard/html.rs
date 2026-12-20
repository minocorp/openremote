const PREFIX: &str = "<html>\r\n<body>\r\n<!--StartFragment-->";
const SUFFIX: &str = "<!--EndFragment-->\r\n</body>\r\n</html>";

pub(crate) fn encode(fragment: &str) -> Vec<u8> {
    let start_html = header(0, 0, 0, 0).len();
    let start_fragment = start_html + PREFIX.len();
    let end_fragment = start_fragment + fragment.len();
    let end_html = end_fragment + SUFFIX.len();
    let mut bytes = header(start_html, end_html, start_fragment, end_fragment).into_bytes();
    bytes.extend_from_slice(PREFIX.as_bytes());
    bytes.extend_from_slice(fragment.as_bytes());
    bytes.extend_from_slice(SUFFIX.as_bytes());
    bytes.push(0);
    bytes
}

pub(crate) fn decode(bytes: &[u8]) -> Option<String> {
    let start = offset(bytes, "StartFragment:")?;
    let end = offset(bytes, "EndFragment:")?;
    let fragment = bytes.get(start..end)?;
    Some(String::from_utf8_lossy(fragment).into_owned())
}

fn header(start_html: usize, end_html: usize, start_fragment: usize, end_fragment: usize) -> String {
    format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    )
}

fn offset(bytes: &[u8], key: &str) -> Option<usize> {
    let end = bytes.iter().position(|&byte| byte == b'<').unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end])
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix(key))
        .and_then(|value| value.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(bytes: &[u8], key: &str) -> usize {
        offset(bytes, key).unwrap()
    }

    #[test]
    fn the_header_points_at_the_document_and_the_fragment() {
        let bytes = encode("<b>안녕</b>");
        assert!(bytes[at(&bytes, "StartHTML:")..].starts_with(b"<html>"));
        assert!(bytes[at(&bytes, "StartFragment:")..].starts_with("<b>안녕</b>".as_bytes()));
        assert!(bytes[at(&bytes, "EndFragment:")..].starts_with(b"<!--EndFragment-->"));
        assert_eq!(at(&bytes, "EndHTML:"), bytes.len() - 1);
        assert_eq!(bytes.last(), Some(&0));
    }

    #[test]
    fn offsets_are_ten_digit_byte_counts() {
        let text = String::from_utf8(encode("<i>x</i>")).unwrap();
        assert!(text.starts_with("Version:0.9\r\nStartHTML:0000000105\r\nEndHTML:"));
    }

    #[test]
    fn fragments_round_trip() {
        for fragment in [
            "<b>bold</b>",
            "",
            "<p>emoji 🎉</p>",
            "<a href=\"https://example.com\">link</a>",
        ] {
            assert_eq!(decode(&encode(fragment)).as_deref(), Some(fragment));
        }
    }

    #[test]
    fn fragments_from_other_applications_are_cut_by_their_offsets() {
        let document = "<html><body><!--StartFragment--><p>Hi</p><!--EndFragment--></body></html>";
        let header_len = 137;
        let start = header_len + document.find("<p>").unwrap();
        let end = header_len + document.find("<!--End").unwrap();
        let bytes = format!(
            "Version:1.0\r\nStartHTML:{header_len:010}\r\nEndHTML:{:010}\r\nStartFragment:{start:010}\r\nEndFragment:{end:010}\r\nSourceURL:https://example.com/\r\n{document}",
            header_len + document.len()
        );
        assert_eq!(bytes.find("<html>"), Some(header_len));
        assert_eq!(decode(bytes.as_bytes()).as_deref(), Some("<p>Hi</p>"));
    }

    #[test]
    fn missing_or_impossible_offsets_yield_nothing() {
        let cases: [&[u8]; 4] = [
            b"",
            b"<html>no header</html>",
            b"Version:0.9\r\nStartFragment:-1\r\nEndFragment:-1\r\n<html></html>",
            b"Version:0.9\r\nStartFragment:0000000040\r\nEndFragment:0000009999\r\n<html></html>",
        ];
        for bytes in cases {
            assert_eq!(decode(bytes), None, "{:?}", String::from_utf8_lossy(bytes));
        }
    }
}
