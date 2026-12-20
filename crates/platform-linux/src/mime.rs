use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use openremote_media::{CallError, ClipboardData, ClipboardFormat};

const TEXT_MIMES: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
const HTML_MIMES: [&str; 1] = ["text/html"];
const PNG_MIMES: [&str; 1] = ["image/png"];
const FILES_MIMES: [&str; 1] = ["text/uri-list"];
const FILE_URI_PREFIX: &str = "file://";
const ALL_FORMATS: [ClipboardFormat; 4] = [
    ClipboardFormat::Text,
    ClipboardFormat::Html,
    ClipboardFormat::Png,
    ClipboardFormat::Files,
];

pub(crate) fn mimes_for(format: ClipboardFormat) -> &'static [&'static str] {
    match format {
        ClipboardFormat::Text => &TEXT_MIMES,
        ClipboardFormat::Html => &HTML_MIMES,
        ClipboardFormat::Png => &PNG_MIMES,
        ClipboardFormat::Files => &FILES_MIMES,
    }
}

pub(crate) fn format_for_mime(mime: &str) -> Option<ClipboardFormat> {
    ALL_FORMATS.into_iter().find(|&format| {
        mimes_for(format)
            .iter()
            .any(|known| known.eq_ignore_ascii_case(mime))
    })
}

pub(crate) fn formats_of(mimes: &[String]) -> Vec<ClipboardFormat> {
    let mut formats: Vec<ClipboardFormat> = mimes.iter().filter_map(|mime| format_for_mime(mime)).collect();
    formats.sort();
    formats.dedup();
    formats
}

pub(crate) fn pick_mime(format: ClipboardFormat, offered: &[String]) -> Option<&str> {
    mimes_for(format).iter().find_map(|wanted| {
        offered
            .iter()
            .map(String::as_str)
            .find(|mime| mime.eq_ignore_ascii_case(wanted))
    })
}

pub(crate) fn mimes_to_offer(formats: &[ClipboardFormat]) -> Vec<&'static str> {
    let mut mimes = Vec::new();
    for &format in formats {
        for mime in mimes_for(format) {
            if !mimes.contains(mime) {
                mimes.push(*mime);
            }
        }
    }
    mimes
}

pub(crate) fn is_own_selection(own: &[String], offered: &[String]) -> bool {
    own.len() == offered.len() && own.iter().all(|mime| offered.contains(mime))
}

pub(crate) fn encode(data: &ClipboardData) -> Vec<u8> {
    match data {
        ClipboardData::Text(text) | ClipboardData::Html(text) => text.as_bytes().to_vec(),
        ClipboardData::Png(bytes) => bytes.to_vec(),
        ClipboardData::Files(paths) => uri_list(paths).into_bytes(),
    }
}

pub(crate) fn decode(format: ClipboardFormat, bytes: Vec<u8>) -> Result<ClipboardData, CallError> {
    match format {
        ClipboardFormat::Text => Ok(ClipboardData::Text(lossy(&bytes))),
        ClipboardFormat::Html => Ok(ClipboardData::Html(lossy(&bytes))),
        ClipboardFormat::Png => Ok(ClipboardData::Png(bytes.into())),
        ClipboardFormat::Files => {
            let paths = parse_uri_list(&lossy(&bytes));
            if paths.is_empty() {
                Err(CallError::NotFound)
            } else {
                Ok(ClipboardData::Files(paths))
            }
        }
    }
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(file_path)
        .collect()
}

fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix(FILE_URI_PREFIX)?;
    let path = if rest.starts_with('/') {
        rest
    } else {
        rest.strip_prefix("localhost")?
    };
    path.starts_with('/')
        .then(|| PathBuf::from(OsString::from_vec(percent_decode(path))))
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = bytes
            .get(index + 1..index + 3)
            .filter(|_| bytes[index] == b'%')
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        if let Some(byte) = escaped {
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    decoded
}

fn uri_list(paths: &[PathBuf]) -> String {
    let mut list = String::new();
    for path in paths {
        list.push_str(FILE_URI_PREFIX);
        list.push_str(&percent_encode(path.as_os_str().as_bytes()));
        list.push_str("\r\n");
    }
    list
}

fn percent_encode(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn every_format_has_its_mime_types_in_order_of_preference() {
        assert_eq!(
            mimes_for(ClipboardFormat::Text),
            ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"]
        );
        assert_eq!(mimes_for(ClipboardFormat::Html), ["text/html"]);
        assert_eq!(mimes_for(ClipboardFormat::Png), ["image/png"]);
        assert_eq!(mimes_for(ClipboardFormat::Files), ["text/uri-list"]);
    }

    #[test]
    fn mime_types_map_back_to_formats_ignoring_case() {
        assert_eq!(format_for_mime("UTF8_STRING"), Some(ClipboardFormat::Text));
        assert_eq!(
            format_for_mime("text/plain;charset=UTF-8"),
            Some(ClipboardFormat::Text)
        );
        assert_eq!(format_for_mime("text/html"), Some(ClipboardFormat::Html));
        assert_eq!(format_for_mime("image/png"), Some(ClipboardFormat::Png));
        assert_eq!(format_for_mime("text/uri-list"), Some(ClipboardFormat::Files));
        assert_eq!(format_for_mime("image/jpeg"), None);
        assert_eq!(format_for_mime("TARGETS"), None);
    }

    #[test]
    fn an_offer_lists_each_known_format_once_in_wire_order() {
        let offered = strings(&["image/png", "text/plain", "TARGETS", "UTF8_STRING", "text/html"]);
        assert_eq!(
            formats_of(&offered),
            vec![ClipboardFormat::Text, ClipboardFormat::Html, ClipboardFormat::Png]
        );
        assert_eq!(formats_of(&strings(&["application/x-unknown"])), Vec::new());
    }

    #[test]
    fn the_most_preferred_offered_mime_type_is_read() {
        let cases = [
            (
                vec!["text/plain", "UTF8_STRING"],
                ClipboardFormat::Text,
                Some("UTF8_STRING"),
            ),
            (
                vec!["text/plain", "UTF8_STRING", "text/plain;charset=utf-8"],
                ClipboardFormat::Text,
                Some("text/plain;charset=utf-8"),
            ),
            (
                vec!["text/plain", "STRING"],
                ClipboardFormat::Text,
                Some("text/plain"),
            ),
            (vec!["text/plain", "UTF8_STRING"], ClipboardFormat::Png, None),
            (vec!["text/plain", "STRING"], ClipboardFormat::Png, None),
        ];
        for (offered, format, picked) in cases {
            assert_eq!(
                pick_mime(format, &strings(&offered)),
                picked,
                "{offered:?} {format:?}"
            );
        }
    }

    #[test]
    fn promising_several_formats_offers_every_mime_type_once() {
        assert_eq!(
            mimes_to_offer(&[ClipboardFormat::Text, ClipboardFormat::Png, ClipboardFormat::Text]),
            [
                "text/plain;charset=utf-8",
                "UTF8_STRING",
                "text/plain",
                "image/png"
            ]
        );
        assert_eq!(mimes_to_offer(&[]), Vec::<&str>::new());
    }

    #[test]
    fn an_offer_with_the_same_mime_types_in_any_order_is_our_own_selection() {
        let cases = [
            (
                ["text/html", "image/png"].as_slice(),
                ["image/png", "text/html"].as_slice(),
                true,
            ),
            (&["text/html", "image/png"], &["image/png"], false),
            (&["text/html", "image/png"], &["image/png", "text/plain"], false),
            (&["text/plain", "image/png"], &["image/png", "text/plain"], true),
            (&["text/plain", "image/png"], &["text/plain"], false),
            (&["text/plain", "image/png"], &["text/plain", "text/html"], false),
        ];
        for (own, offered, expected) in cases {
            assert_eq!(
                is_own_selection(&strings(own), &strings(offered)),
                expected,
                "{own:?} {offered:?}"
            );
        }
    }

    #[test]
    fn text_html_and_png_round_trip_through_bytes() {
        let items = [
            ClipboardData::Text("안녕 hello".to_owned()),
            ClipboardData::Text("안녕 \u{1F600}".to_owned()),
            ClipboardData::Html("<b>bold</b>".to_owned()),
            ClipboardData::Png(vec![0x89, b'P', b'N', b'G', 0, 255].into()),
        ];
        for item in items {
            assert_eq!(decode(item.format(), encode(&item)), Ok(item));
        }
    }

    #[test]
    fn png_bytes_are_not_changed() {
        let png = ClipboardData::Png(vec![0x89, b'P', b'N', b'G', 0, 255].into());
        assert_eq!(encode(&png), vec![0x89, b'P', b'N', b'G', 0, 255]);
    }

    #[test]
    fn invalid_utf8_text_is_repaired_instead_of_rejected() {
        assert_eq!(
            decode(ClipboardFormat::Text, vec![b'a', 0xff, b'b']),
            Ok(ClipboardData::Text("a\u{fffd}b".to_owned()))
        );
    }

    #[test]
    fn files_become_a_uri_list_with_percent_encoded_paths() {
        let cases = [
            (
                vec!["/home/alice/notes.txt", "/home/alice/my photos/a#1.png"],
                "file:///home/alice/notes.txt\r\nfile:///home/alice/my%20photos/a%231.png\r\n",
            ),
            (
                vec!["/home/alice/a b.txt", "/home/alice/한글#1.png"],
                "file:///home/alice/a%20b.txt\r\nfile:///home/alice/%ED%95%9C%EA%B8%80%231.png\r\n",
            ),
        ];
        for (paths, list) in cases {
            let files = ClipboardData::Files(paths.into_iter().map(PathBuf::from).collect());
            let bytes = encode(&files);
            assert_eq!(String::from_utf8(bytes.clone()).as_deref(), Ok(list));
            assert_eq!(decode(ClipboardFormat::Files, bytes), Ok(files));
        }
    }

    #[test]
    fn a_uri_list_skips_comments_and_foreign_uris() {
        let crlf = "# copied\r\nhttps://example.com/a.png\r\nfile://localhost/tmp/a%2Fb\r\nfile://other-host/x\r\nfile:///tmp/c\r\n";
        assert_eq!(
            parse_uri_list(crlf),
            vec![PathBuf::from("/tmp/a/b"), PathBuf::from("/tmp/c")]
        );
        let lf = b"# copied\nhttps://example.com/a\nfile://localhost/tmp/x\nfile:///tmp/y%2Bz\n";
        assert_eq!(
            decode(ClipboardFormat::Files, lf.to_vec()),
            Ok(ClipboardData::Files(vec![
                PathBuf::from("/tmp/x"),
                PathBuf::from("/tmp/y+z")
            ]))
        );
    }

    #[test]
    fn a_uri_list_without_files_is_not_found() {
        for list in [b"# nothing\r\n".as_slice(), b"https://example.com/a\n"] {
            assert_eq!(
                decode(ClipboardFormat::Files, list.to_vec()),
                Err(CallError::NotFound),
                "{list:?}"
            );
        }
    }

    #[test]
    fn broken_percent_escapes_are_kept_as_they_are() {
        assert_eq!(percent_decode("/a%zz%4"), b"/a%zz%4".to_vec());
        assert_eq!(percent_decode("/%ED%95%9C"), "/한".as_bytes().to_vec());
    }
}
