mod main_thread;
mod offering;
mod reading;

#[cfg(test)]
mod live_tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gtk4::gdk::{self, prelude::*};
use gtk4::glib::{SendWeakRef, SignalHandlerId};
use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};

use self::main_thread::{on_main_thread, post};
use self::offering::Offering;
use crate::mime::{formats_of, mimes_to_offer};

static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub struct GtkClipboard {
    owner: u64,
    watching: Option<Watching>,
}

impl GtkClipboard {
    pub fn new() -> Self {
        Self {
            owner: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
            watching: None,
        }
    }

    fn offer(
        &self,
        formats: &[ClipboardFormat],
        provider: Arc<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        let mimes = mimes_to_offer(formats);
        if mimes.is_empty() {
            return Err(CallError::Failed("there is nothing to offer".to_owned()));
        }
        let owner = self.owner;
        on_main_thread(move || async move {
            let offering = Offering::new(owner, mimes, provider);
            display_clipboard()?
                .set_content(Some(&offering))
                .map_err(|error| CallError::Failed(error.to_string()))
        })
    }
}

impl Default for GtkClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardBackend for GtkClipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        self.unwatch();
        let owner = self.owner;
        let watching = on_main_thread(move || async move {
            let clipboard = display_clipboard()?;
            let handler = clipboard.connect_changed(move |clipboard| {
                if let Some(formats) = copied(is_own(clipboard, owner), &mime_types(clipboard)) {
                    sink.changed(formats);
                }
            });
            Ok(Watching {
                clipboard: clipboard.downgrade().into(),
                handler,
            })
        })?;
        self.watching = Some(watching);
        Ok(())
    }

    fn unwatch(&mut self) {
        if let Some(watching) = self.watching.take() {
            post(move || watching.stop());
        }
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        on_main_thread(move || reading::read(format))
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        self.offer(formats, Arc::from(provider))
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let formats: Vec<ClipboardFormat> = items.iter().map(ClipboardData::format).collect();
        self.offer(&formats, Arc::new(ReadyItems(items.to_vec())))
    }
}

impl Drop for GtkClipboard {
    fn drop(&mut self) {
        self.unwatch();
    }
}

#[derive(Debug)]
struct Watching {
    clipboard: SendWeakRef<gdk::Clipboard>,
    handler: SignalHandlerId,
}

impl Watching {
    fn stop(self) {
        if let Some(clipboard) = self.clipboard.upgrade() {
            clipboard.disconnect(self.handler);
        }
    }
}

struct ReadyItems(Vec<ClipboardData>);

impl ClipboardProvider for ReadyItems {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.0
            .iter()
            .find(|item| item.format() == format)
            .cloned()
            .ok_or(CallError::NotFound)
    }
}

fn display_clipboard() -> Result<gdk::Clipboard, CallError> {
    gdk::Display::default()
        .map(|display| display.clipboard())
        .ok_or(CallError::Disconnected)
}

fn is_own(clipboard: &gdk::Clipboard, owner: u64) -> bool {
    clipboard
        .content()
        .and_downcast::<Offering>()
        .is_some_and(|offering| offering.owner() == Some(owner))
}

fn mime_types(clipboard: &gdk::Clipboard) -> Vec<String> {
    clipboard
        .formats()
        .mime_types()
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn copied(own: bool, mimes: &[String]) -> Option<Vec<ClipboardFormat>> {
    if own {
        return None;
    }
    Some(formats_of(mimes)).filter(|formats| !formats.is_empty())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn a_change_made_by_someone_else_reports_the_known_formats() {
        let cases = [
            (
                strings(&["text/plain;charset=utf-8", "text/html", "image/jpeg"]),
                Some(vec![ClipboardFormat::Text, ClipboardFormat::Html]),
            ),
            (
                strings(&["text/uri-list", "image/png"]),
                Some(vec![ClipboardFormat::Png, ClipboardFormat::Files]),
            ),
            (strings(&["application/x-unknown"]), None),
            (Vec::new(), None),
        ];
        for (mimes, expected) in cases {
            assert_eq!(copied(false, &mimes), expected, "{mimes:?}");
        }
    }

    #[test]
    fn a_change_made_by_this_backend_is_not_reported() {
        assert_eq!(copied(true, &strings(&["text/plain;charset=utf-8"])), None);
    }

    #[test]
    fn written_items_are_provided_by_their_format() {
        let items = ReadyItems(vec![
            ClipboardData::Text("hello".to_owned()),
            ClipboardData::Files(vec![PathBuf::from("/home/alice/notes.txt")]),
        ]);
        assert_eq!(
            items.provide(ClipboardFormat::Text),
            Ok(ClipboardData::Text("hello".to_owned()))
        );
        assert_eq!(
            items.provide(ClipboardFormat::Files),
            Ok(ClipboardData::Files(vec![PathBuf::from("/home/alice/notes.txt")]))
        );
        assert_eq!(items.provide(ClipboardFormat::Png), Err(CallError::NotFound));
    }

    #[test]
    fn every_backend_owns_its_writes_under_its_own_name() {
        let (first, second) = (GtkClipboard::new(), GtkClipboard::new());
        assert_ne!(first.owner, second.owner);
    }
}
