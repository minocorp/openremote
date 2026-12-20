use std::{
    ffi::OsStr,
    fmt::Write,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
};

use openremote_media::{Bytes, ClipboardData, ClipboardFormat};

const FILE_SCHEME: &str = "file://";
const LOCAL_HOST: &str = "localhost";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Utf8String,
    PlainUtf8,
    Latin1String,
    Html,
    Png,
    UriList,
}

impl Target {
    pub(super) const fn format(self) -> ClipboardFormat {
        match self {
            Self::Utf8String | Self::PlainUtf8 | Self::Latin1String => ClipboardFormat::Text,
            Self::Html => ClipboardFormat::Html,
            Self::Png => ClipboardFormat::Png,
            Self::UriList => ClipboardFormat::Files,
        }
    }

    pub(super) const fn offered_for(format: ClipboardFormat) -> &'static [Self] {
        match format {
            ClipboardFormat::Text => &[Self::Utf8String, Self::PlainUtf8, Self::Latin1String],
            ClipboardFormat::Html => &[Self::Html],
            ClipboardFormat::Png => &[Self::Png],
            ClipboardFormat::Files => &[Self::UriList],
        }
    }
}

pub(super) fn formats_of(targets: &[Target]) -> Vec<ClipboardFormat> {
    let mut formats: Vec<_> = targets.iter().map(|target| target.format()).collect();
    formats.sort_unstable();
    formats.dedup();
    formats
}

pub(super) fn best_target(format: ClipboardFormat, available: &[Target]) -> Option<Target> {
    Target::offered_for(format)
        .iter()
        .copied()
        .find(|target| available.contains(target))
}

pub(super) fn targets_to_offer(formats: &[ClipboardFormat]) -> Vec<Target> {
    formats
        .iter()
        .flat_map(|&format| Target::offered_for(format).iter().copied())
        .collect()
}

pub(super) fn encode(data: &ClipboardData, target: Target) -> Option<Vec<u8>> {
    match (data, target) {
        (ClipboardData::Text(text), Target::Utf8String | Target::PlainUtf8) => {
            Some(text.clone().into_bytes())
        }
        (ClipboardData::Text(text), Target::Latin1String) => Some(latin1(text)),
        (ClipboardData::Html(html), Target::Html) => Some(html.clone().into_bytes()),
        (ClipboardData::Png(png), Target::Png) => Some(png.to_vec()),
        (ClipboardData::Files(paths), Target::UriList) => Some(uri_list(paths)),
        _ => None,
    }
}

pub(super) fn decode(target: Target, bytes: Vec<u8>) -> Option<ClipboardData> {
    match target {
        Target::Utf8String | Target::PlainUtf8 => Some(ClipboardData::Text(utf8(bytes))),
        Target::Latin1String => Some(ClipboardData::Text(bytes.into_iter().map(char::from).collect())),
        Target::Html => Some(ClipboardData::Html(utf8(bytes))),
        Target::Png => Some(ClipboardData::Png(Bytes::from(bytes))),
        Target::UriList => {
            let paths = paths_from_uri_list(&utf8(bytes));
            (!paths.is_empty()).then_some(ClipboardData::Files(paths))
        }
    }
}

fn utf8(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

fn latin1(text: &str) -> Vec<u8> {
    text.chars()
        .map(|character| u8::try_from(u32::from(character)).unwrap_or(b'?'))
        .collect()
}

fn uri_list(paths: &[PathBuf]) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths {
        list.extend_from_slice(FILE_SCHEME.as_bytes());
        list.extend_from_slice(percent_encoded(path.as_os_str()).as_bytes());
        list.extend_from_slice(b"\r\n");
    }
    list
}

fn percent_encoded(path: &OsStr) -> String {
    let mut encoded = String::new();
    for &byte in path.as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = bytes
            .get(index + 1..index + 3)
            .filter(|_| bytes[index] == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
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

fn paths_from_uri_list(list: &str) -> Vec<PathBuf> {
    list.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.strip_prefix(FILE_SCHEME))
        .map(|rest| rest.strip_prefix(LOCAL_HOST).unwrap_or(rest))
        .filter(|path| path.starts_with('/'))
        .map(|path| PathBuf::from(std::ffi::OsString::from_vec(percent_decoded(path))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_has_targets_that_map_back_to_it() {
        for format in [
            ClipboardFormat::Text,
            ClipboardFormat::Html,
            ClipboardFormat::Png,
            ClipboardFormat::Files,
        ] {
            assert_ne!(Target::offered_for(format).len(), 0);
            for target in Target::offered_for(format) {
                assert_eq!(target.format(), format);
            }
        }
    }

    #[test]
    fn text_is_offered_as_utf8_before_latin1_and_files_as_a_uri_list() {
        assert_eq!(
            targets_to_offer(&[ClipboardFormat::Text, ClipboardFormat::Files]),
            [
                Target::Utf8String,
                Target::PlainUtf8,
                Target::Latin1String,
                Target::UriList
            ]
        );
    }

    #[test]
    fn targets_collapse_into_sorted_unique_formats() {
        assert_eq!(
            formats_of(&[
                Target::Png,
                Target::Latin1String,
                Target::Utf8String,
                Target::Html,
                Target::Png
            ]),
            [ClipboardFormat::Text, ClipboardFormat::Html, ClipboardFormat::Png]
        );
        assert_eq!(formats_of(&[]), Vec::<ClipboardFormat>::new());
    }

    #[test]
    fn the_best_text_target_is_the_most_capable_one_the_owner_has() {
        assert_eq!(
            best_target(ClipboardFormat::Text, &[Target::Latin1String, Target::PlainUtf8]),
            Some(Target::PlainUtf8)
        );
        assert_eq!(
            best_target(ClipboardFormat::Text, &[Target::Latin1String, Target::Utf8String]),
            Some(Target::Utf8String)
        );
        assert_eq!(best_target(ClipboardFormat::Png, &[Target::Html]), None);
    }

    #[test]
    fn text_is_sent_as_utf8_or_lossy_latin1() {
        let text = ClipboardData::Text("caf\u{e9} \u{d55c}".to_owned());
        assert_eq!(
            encode(&text, Target::Utf8String),
            Some("caf\u{e9} \u{d55c}".as_bytes().to_vec())
        );
        assert_eq!(
            encode(&text, Target::Latin1String),
            Some(vec![b'c', b'a', b'f', 0xe9, b' ', b'?'])
        );
    }

    #[test]
    fn data_is_only_encoded_for_its_own_format() {
        let html = ClipboardData::Html("<b>x</b>".to_owned());
        assert_eq!(encode(&html, Target::Html), Some(b"<b>x</b>".to_vec()));
        assert_eq!(encode(&html, Target::Utf8String), None);
        assert_eq!(
            encode(&ClipboardData::Png(Bytes::from_static(&[1, 2])), Target::Png),
            Some(vec![1, 2])
        );
        assert_eq!(encode(&ClipboardData::Png(Bytes::new()), Target::UriList), None);
    }

    #[test]
    fn received_bytes_decode_per_target() {
        assert_eq!(
            decode(Target::Utf8String, "h\u{e9}".as_bytes().to_vec()),
            Some(ClipboardData::Text("h\u{e9}".to_owned()))
        );
        assert_eq!(
            decode(Target::Latin1String, vec![b'h', 0xe9]),
            Some(ClipboardData::Text("h\u{e9}".to_owned()))
        );
        assert_eq!(
            decode(Target::Html, b"<i>".to_vec()),
            Some(ClipboardData::Html("<i>".to_owned()))
        );
        assert_eq!(
            decode(Target::Png, vec![9]),
            Some(ClipboardData::Png(Bytes::from_static(&[9])))
        );
        assert_eq!(
            decode(Target::Utf8String, vec![b'a', 0xff]),
            Some(ClipboardData::Text("a\u{fffd}".to_owned()))
        );
    }

    #[test]
    fn files_travel_as_percent_encoded_uri_lists() {
        let paths = vec![
            PathBuf::from("/home/alice/My Files/\u{d55c}.txt"),
            PathBuf::from("/tmp/a%b"),
        ];
        let list = encode(&ClipboardData::Files(paths.clone()), Target::UriList).unwrap();
        assert_eq!(
            String::from_utf8(list.clone()).unwrap(),
            "file:///home/alice/My%20Files/%ED%95%9C.txt\r\nfile:///tmp/a%25b\r\n"
        );
        assert_eq!(decode(Target::UriList, list), Some(ClipboardData::Files(paths)));
    }

    #[test]
    fn uri_lists_skip_comments_remote_hosts_and_non_files() {
        let list = "# copied\r\nfile://localhost/srv/a.txt\r\nhttps://example.com/x\r\nfile://other/b\r\nfile:///srv/c%20d\r\n\r\n";
        assert_eq!(
            decode(Target::UriList, list.as_bytes().to_vec()),
            Some(ClipboardData::Files(vec![
                PathBuf::from("/srv/a.txt"),
                PathBuf::from("/srv/c d")
            ]))
        );
        assert_eq!(decode(Target::UriList, b"# nothing\r\n".to_vec()), None);
    }

    #[test]
    fn broken_escapes_are_kept_as_they_are() {
        assert_eq!(percent_decoded("a%zzb%4"), b"a%zzb%4");
        assert_eq!(percent_decoded("%41%2f"), b"A/");
    }
}
