use openremote_media::ClipboardFormat;

use super::{FILE_URL, HTML, PNG, TEXT};

pub(crate) const TIFF: &str = "public.tiff";
const PRIVATE_MARKERS: [&str; 2] = ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"];

pub(crate) fn format_of(type_identifier: &str) -> Option<ClipboardFormat> {
    match type_identifier {
        TEXT => Some(ClipboardFormat::Text),
        HTML => Some(ClipboardFormat::Html),
        PNG | TIFF => Some(ClipboardFormat::Png),
        FILE_URL => Some(ClipboardFormat::Files),
        _ => None,
    }
}

pub(crate) fn offered_formats<'a>(types: impl IntoIterator<Item = &'a str>) -> Vec<ClipboardFormat> {
    let types: Vec<&str> = types.into_iter().collect();
    if types.iter().any(|kind| PRIVATE_MARKERS.contains(kind)) {
        return Vec::new();
    }
    let mut formats: Vec<ClipboardFormat> = types.into_iter().filter_map(format_of).collect();
    formats.sort_unstable();
    formats.dedup();
    formats
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::type_identifier;

    #[test]
    fn every_format_round_trips_through_its_type_identifier() {
        for format in [
            ClipboardFormat::Text,
            ClipboardFormat::Html,
            ClipboardFormat::Png,
            ClipboardFormat::Files,
        ] {
            assert_eq!(format_of(type_identifier(format)), Some(format));
        }
    }

    #[test]
    fn pasteboard_types_map_to_the_formats_the_protocol_knows() {
        let types = [
            "public.utf8-plain-text",
            "public.rtf",
            "public.html",
            "public.tiff",
            "com.apple.flat-rtfd",
        ];
        assert_eq!(
            offered_formats(types),
            [ClipboardFormat::Text, ClipboardFormat::Html, ClipboardFormat::Png]
        );
    }

    #[test]
    fn png_and_tiff_together_offer_one_image() {
        assert_eq!(
            offered_formats(["public.png", "public.tiff"]),
            [ClipboardFormat::Png]
        );
    }

    #[test]
    fn copied_files_are_offered_as_a_file_list() {
        assert_eq!(
            offered_formats(["public.file-url", "public.utf8-plain-text"]),
            [ClipboardFormat::Text, ClipboardFormat::Files]
        );
    }

    #[test]
    fn concealed_or_transient_contents_are_never_offered() {
        assert_eq!(
            offered_formats(["public.utf8-plain-text", "org.nspasteboard.ConcealedType"]),
            []
        );
        assert_eq!(
            offered_formats(["org.nspasteboard.TransientType", "public.png"]),
            []
        );
    }
}
