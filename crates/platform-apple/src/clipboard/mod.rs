#[cfg(target_os = "macos")]
mod change;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod offer;

#[cfg(target_os = "ios")]
pub use ios::PasteButtonClipboard;
#[cfg(target_os = "macos")]
pub use mac::PasteboardClipboard;
use openremote_media::ClipboardFormat;

pub(crate) const TEXT: &str = "public.utf8-plain-text";
pub(crate) const HTML: &str = "public.html";
pub(crate) const PNG: &str = "public.png";
pub(crate) const FILE_URL: &str = "public.file-url";

pub(crate) const fn type_identifier(format: ClipboardFormat) -> &'static str {
    match format {
        ClipboardFormat::Text => TEXT,
        ClipboardFormat::Html => HTML,
        ClipboardFormat::Png => PNG,
        ClipboardFormat::Files => FILE_URL,
    }
}

pub(crate) fn promisable(formats: &[ClipboardFormat]) -> Vec<ClipboardFormat> {
    let mut promised: Vec<ClipboardFormat> = formats
        .iter()
        .copied()
        .filter(|format| *format != ClipboardFormat::Files)
        .collect();
    promised.sort_unstable();
    promised.dedup();
    promised
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_never_promised_on_the_clipboard() {
        assert_eq!(
            promisable(&[
                ClipboardFormat::Files,
                ClipboardFormat::Text,
                ClipboardFormat::Text
            ]),
            [ClipboardFormat::Text]
        );
    }
}
