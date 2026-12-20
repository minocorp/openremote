use std::sync::Arc;

use openremote_media::{CallError, ClipboardData, ClipboardFormat, ClipboardProvider};

use crate::mime::{format_for_mime, formats_of, is_own_selection, mimes_for, mimes_to_offer, pick_mime};

#[derive(Clone)]
pub(super) enum Content {
    Promised(Arc<dyn ClipboardProvider>),
    Written(Arc<[ClipboardData]>),
}

impl Content {
    pub(super) fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        match self {
            Self::Promised(provider) => provider.provide(format),
            Self::Written(items) => items
                .iter()
                .find(|item| item.format() == format)
                .cloned()
                .ok_or(CallError::NotFound),
        }
    }
}

pub(super) struct Published {
    pub(super) mimes: Vec<String>,
    formats: Vec<ClipboardFormat>,
    content: Content,
}

pub(super) struct Transfer {
    pub(super) format: ClipboardFormat,
    pub(super) content: Content,
}

impl Published {
    pub(super) fn new(formats: Vec<ClipboardFormat>, content: Content) -> Self {
        Self {
            mimes: mimes_to_offer(&formats).into_iter().map(str::to_owned).collect(),
            formats,
            content,
        }
    }

    pub(super) fn request(&self, mime: &str) -> Option<Transfer> {
        let format = format_for_mime(mime).filter(|format| self.formats.contains(format))?;
        Some(Transfer {
            format,
            content: self.content.clone(),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
    Ours,
    Foreign(Vec<ClipboardFormat>),
}

pub(super) fn classify(
    published: Option<&Published>,
    session_is_owner: Option<bool>,
    offered: &[String],
) -> Change {
    let ours = session_is_owner
        .unwrap_or_else(|| published.is_some_and(|published| is_own_selection(&published.mimes, offered)));
    if ours {
        Change::Ours
    } else {
        Change::Foreign(formats_of(offered))
    }
}

pub(super) fn mime_to_read(selection: Option<&[String]>, format: ClipboardFormat) -> Option<String> {
    match selection {
        Some(offered) => pick_mime(format, offered).map(str::to_owned),
        None => mimes_for(format).first().map(|mime| (*mime).to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    struct Fixed(Mutex<Vec<ClipboardFormat>>);

    impl ClipboardProvider for Fixed {
        fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
            self.0.lock().unwrap().push(format);
            match format {
                ClipboardFormat::Text => Ok(ClipboardData::Text("from the viewer".to_owned())),
                _ => Err(CallError::NotFound),
            }
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn promised(formats: &[ClipboardFormat]) -> (Published, Arc<Fixed>) {
        let provider = Arc::new(Fixed(Mutex::new(Vec::new())));
        let content = Content::Promised(Arc::<Fixed>::clone(&provider));
        (Published::new(formats.to_vec(), content), provider)
    }

    #[test]
    fn a_promise_asks_the_provider_only_when_a_transfer_arrives() {
        let (published, provider) = promised(&[ClipboardFormat::Text]);
        assert!(provider.0.lock().unwrap().is_empty());
        let transfer = published.request("UTF8_STRING").unwrap();
        assert_eq!(transfer.format, ClipboardFormat::Text);
        assert_eq!(
            transfer.content.provide(transfer.format),
            Ok(ClipboardData::Text("from the viewer".to_owned()))
        );
        assert_eq!(*provider.0.lock().unwrap(), vec![ClipboardFormat::Text]);
    }

    #[test]
    fn a_transfer_for_a_mime_type_nobody_promised_is_refused() {
        let (published, _) = promised(&[ClipboardFormat::Text]);
        assert!(published.request("image/png").is_none());
        assert!(published.request("application/x-unknown").is_none());
    }

    #[test]
    fn a_failing_provider_fails_the_transfer() {
        let (published, _) = promised(&[ClipboardFormat::Text, ClipboardFormat::Png]);
        let transfer = published.request("image/png").unwrap();
        assert_eq!(
            transfer.content.provide(transfer.format),
            Err(CallError::NotFound)
        );
    }

    #[test]
    fn written_items_are_handed_out_by_format() {
        let items: Arc<[ClipboardData]> = Arc::from(vec![
            ClipboardData::Text("a".to_owned()),
            ClipboardData::Html("<i>a</i>".to_owned()),
        ]);
        let content = Content::Written(items);
        assert_eq!(
            content.provide(ClipboardFormat::Html),
            Ok(ClipboardData::Html("<i>a</i>".to_owned()))
        );
        assert_eq!(content.provide(ClipboardFormat::Png), Err(CallError::NotFound));
    }

    #[test]
    fn a_published_selection_offers_the_mime_types_of_its_formats() {
        let (published, _) = promised(&[ClipboardFormat::Html, ClipboardFormat::Files]);
        assert_eq!(published.mimes, strings(&["text/html", "text/uri-list"]));
    }

    #[test]
    fn the_session_saying_it_owns_the_selection_means_it_is_ours() {
        assert_eq!(
            classify(None, Some(true), &strings(&["text/plain"])),
            Change::Ours
        );
    }

    #[test]
    fn a_selection_of_another_application_reports_its_known_formats() {
        assert_eq!(
            classify(
                None,
                Some(false),
                &strings(&["text/html", "text/plain", "x/unknown"])
            ),
            Change::Foreign(vec![ClipboardFormat::Text, ClipboardFormat::Html])
        );
        assert_eq!(
            classify(None, None, &strings(&["x/unknown"])),
            Change::Foreign(Vec::new())
        );
    }

    #[test]
    fn without_an_owner_flag_the_same_mime_types_as_ours_count_as_ours() {
        let (published, _) = promised(&[ClipboardFormat::Png]);
        assert_eq!(
            classify(Some(&published), None, &strings(&["image/png"])),
            Change::Ours
        );
        assert_eq!(
            classify(Some(&published), None, &strings(&["image/png", "text/plain"])),
            Change::Foreign(vec![ClipboardFormat::Text, ClipboardFormat::Png])
        );
    }

    #[test]
    fn the_read_mime_type_comes_from_the_offer_or_defaults_to_the_first_one() {
        let offered = strings(&["text/plain", "image/png"]);
        assert_eq!(
            mime_to_read(Some(&offered), ClipboardFormat::Text).as_deref(),
            Some("text/plain")
        );
        assert_eq!(mime_to_read(Some(&offered), ClipboardFormat::Html), None);
        assert_eq!(
            mime_to_read(None, ClipboardFormat::Text).as_deref(),
            Some("text/plain;charset=utf-8")
        );
    }
}
