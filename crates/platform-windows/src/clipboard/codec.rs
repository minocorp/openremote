use openremote_media::{Bytes, ClipboardData, ClipboardFormat};

use super::{drop_files, html, image, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Native {
    UnicodeText,
    Html,
    Png,
    DibV5,
    Dib,
    HDrop,
}

impl Native {
    pub(crate) const ALL: [Self; 6] = [
        Self::UnicodeText,
        Self::Html,
        Self::Png,
        Self::DibV5,
        Self::Dib,
        Self::HDrop,
    ];

    pub(crate) const fn format(self) -> ClipboardFormat {
        match self {
            Self::UnicodeText => ClipboardFormat::Text,
            Self::Html => ClipboardFormat::Html,
            Self::Png | Self::DibV5 | Self::Dib => ClipboardFormat::Png,
            Self::HDrop => ClipboardFormat::Files,
        }
    }

    pub(crate) const fn offered(format: ClipboardFormat) -> &'static [Self] {
        match format {
            ClipboardFormat::Text => &[Self::UnicodeText],
            ClipboardFormat::Html => &[Self::Html],
            ClipboardFormat::Png => &[Self::Png, Self::DibV5],
            ClipboardFormat::Files => &[Self::HDrop],
        }
    }

    pub(crate) const fn readable(format: ClipboardFormat) -> &'static [Self] {
        match format {
            ClipboardFormat::Png => &[Self::Png, Self::DibV5, Self::Dib],
            other => Self::offered(other),
        }
    }

    pub(crate) fn encode(self, data: &ClipboardData) -> Option<Vec<u8>> {
        match (self, data) {
            (Self::UnicodeText, ClipboardData::Text(value)) => Some(text::encode(value)),
            (Self::Html, ClipboardData::Html(value)) => Some(html::encode(value)),
            (Self::Png, ClipboardData::Png(png)) => Some(png.to_vec()),
            (Self::DibV5, ClipboardData::Png(png)) => image::png_to_dibv5(png),
            (Self::HDrop, ClipboardData::Files(paths)) => Some(drop_files::encode(paths)),
            _ => None,
        }
    }

    pub(crate) fn decode(self, bytes: &[u8]) -> Option<ClipboardData> {
        match self {
            Self::UnicodeText => Some(ClipboardData::Text(text::decode(bytes))),
            Self::Html => html::decode(bytes).map(ClipboardData::Html),
            Self::Png => Some(ClipboardData::Png(Bytes::copy_from_slice(bytes))),
            Self::DibV5 | Self::Dib => {
                image::dib_to_png(bytes).map(|png| ClipboardData::Png(Bytes::from(png)))
            }
            Self::HDrop => drop_files::decode(bytes).map(ClipboardData::Files),
        }
    }
}

pub(crate) fn present(mut available: impl FnMut(Native) -> bool) -> Vec<ClipboardFormat> {
    let mut formats: Vec<ClipboardFormat> = Native::ALL
        .into_iter()
        .filter(|&native| available(native))
        .map(Native::format)
        .collect();
    formats.dedup();
    formats
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const FORMATS: [ClipboardFormat; 4] = [
        ClipboardFormat::Text,
        ClipboardFormat::Html,
        ClipboardFormat::Png,
        ClipboardFormat::Files,
    ];

    #[test]
    fn every_offered_and_readable_native_format_carries_its_own_format() {
        for format in FORMATS {
            for native in Native::offered(format).iter().chain(Native::readable(format)) {
                assert_eq!(native.format(), format, "{native:?}");
            }
        }
    }

    #[test]
    fn images_are_offered_as_png_and_bitmap_and_read_from_either() {
        assert_eq!(
            Native::offered(ClipboardFormat::Png),
            [Native::Png, Native::DibV5]
        );
        assert_eq!(
            Native::readable(ClipboardFormat::Png),
            [Native::Png, Native::DibV5, Native::Dib]
        );
        assert_eq!(Native::readable(ClipboardFormat::Text), [Native::UnicodeText]);
    }

    #[test]
    fn present_formats_are_listed_once_in_order() {
        let cases: [(&[Native], Vec<ClipboardFormat>); 4] = [
            (&[], vec![]),
            (&[Native::Dib, Native::DibV5], vec![ClipboardFormat::Png]),
            (
                &[Native::HDrop, Native::UnicodeText, Native::Png],
                vec![
                    ClipboardFormat::Text,
                    ClipboardFormat::Png,
                    ClipboardFormat::Files,
                ],
            ),
            (&Native::ALL, FORMATS.to_vec()),
        ];
        for (available, formats) in cases {
            assert_eq!(
                present(|native| available.contains(&native)),
                formats,
                "{available:?}"
            );
        }
    }

    #[test]
    fn every_offered_native_format_round_trips_its_data() {
        let png = Bytes::from(
            image::dib_to_png(&{
                let mut dib = vec![40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0];
                dib.extend([0; 24]);
                dib.extend([0, 0, 255, 0]);
                dib
            })
            .unwrap(),
        );
        let items = [
            ClipboardData::Text("hello from Mac mini".to_owned()),
            ClipboardData::Html("<b>hello</b>".to_owned()),
            ClipboardData::Files(vec![PathBuf::from("C:\\Users\\alice\\a.txt")]),
            ClipboardData::Png(png.clone()),
        ];
        for item in &items {
            for &native in Native::offered(item.format()) {
                let bytes = native.encode(item).unwrap();
                let decoded = native.decode(&bytes).unwrap();
                match (item, &decoded) {
                    (ClipboardData::Png(_), ClipboardData::Png(decoded)) => {
                        assert_eq!(
                            image::png_to_dibv5(decoded),
                            image::png_to_dibv5(&png),
                            "{native:?}"
                        );
                    }
                    _ => assert_eq!(&decoded, item, "{native:?}"),
                }
            }
        }
    }

    #[test]
    fn data_of_another_format_is_not_encoded() {
        let text = ClipboardData::Text("plain".to_owned());
        for native in [
            Native::Html,
            Native::Png,
            Native::DibV5,
            Native::Dib,
            Native::HDrop,
        ] {
            assert_eq!(native.encode(&text), None, "{native:?}");
        }
        assert_eq!(Native::Dib.encode(&ClipboardData::Png(Bytes::new())), None);
    }

    #[test]
    fn unreadable_bytes_decode_to_nothing() {
        for native in [Native::Html, Native::DibV5, Native::Dib, Native::HDrop] {
            assert_eq!(native.decode(b"\x01\x02"), None, "{native:?}");
        }
    }
}
