use std::fmt;
use std::sync::Arc;

use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};
use parking_lot::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardCall {
    Watch,
    Unwatch,
    Read(ClipboardFormat),
    Promise(Vec<ClipboardFormat>),
    Write(Vec<ClipboardData>),
}

#[derive(Clone, Default)]
pub struct FakeClipboard {
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    calls: Vec<ClipboardCall>,
    sink: Option<Arc<dyn ClipboardSink>>,
    contents: Vec<ClipboardData>,
    promise: Option<Promise>,
}

struct Promise {
    formats: Vec<ClipboardFormat>,
    provider: Arc<dyn ClipboardProvider>,
}

impl FakeClipboard {
    pub fn calls(&self) -> Vec<ClipboardCall> {
        self.shared.lock().calls.clone()
    }

    pub fn contents(&self) -> Vec<ClipboardData> {
        self.shared.lock().contents.clone()
    }

    pub fn promised(&self) -> Vec<ClipboardFormat> {
        self.shared
            .lock()
            .promise
            .as_ref()
            .map_or_default(|promise| promise.formats.clone())
    }

    pub fn copy(&self, items: Vec<ClipboardData>) {
        let formats = items.iter().map(ClipboardData::format).collect();
        let sink = {
            let mut shared = self.shared.lock();
            shared.contents = items;
            shared.promise = None;
            shared.sink.clone()
        };
        if let Some(sink) = sink {
            sink.changed(formats);
        }
    }

    pub fn paste(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        let provider = self.shared.lock().provider_for(format);
        match provider {
            Some(provider) => provider.provide(format),
            None => self.shared.lock().stored(format),
        }
    }
}

impl fmt::Debug for FakeClipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeClipboard")
            .field("contents", &self.contents())
            .finish_non_exhaustive()
    }
}

impl Shared {
    fn provider_for(&self, format: ClipboardFormat) -> Option<Arc<dyn ClipboardProvider>> {
        let promise = self
            .promise
            .as_ref()
            .filter(|promise| promise.formats.contains(&format))?;
        Some(Arc::clone(&promise.provider))
    }

    fn stored(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.contents
            .iter()
            .find(|item| item.format() == format)
            .cloned()
            .ok_or(CallError::NotFound)
    }
}

impl ClipboardBackend for FakeClipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(ClipboardCall::Watch);
        shared.sink = Some(Arc::from(sink));
        Ok(())
    }

    fn unwatch(&mut self) {
        let mut shared = self.shared.lock();
        shared.calls.push(ClipboardCall::Unwatch);
        shared.sink = None;
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(ClipboardCall::Read(format));
        shared.stored(format)
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(ClipboardCall::Promise(formats.to_vec()));
        shared.contents.clear();
        shared.promise = Some(Promise {
            formats: formats.to_vec(),
            provider: Arc::from(provider),
        });
        Ok(())
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(ClipboardCall::Write(items.to_vec()));
        shared.contents = items.to_vec();
        shared.promise = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::witness::{Seen, Witness};

    fn text(value: &str) -> ClipboardData {
        ClipboardData::Text(value.to_owned())
    }

    #[test]
    fn a_local_copy_notifies_the_watcher_and_becomes_readable() {
        let mut clipboard = FakeClipboard::default();
        let witness = Witness::default();
        clipboard.watch(witness.boxed()).unwrap();
        clipboard.copy(vec![
            text("hello"),
            ClipboardData::Html("<b>hello</b>".to_owned()),
        ]);
        assert_eq!(
            witness.take(),
            vec![Seen::Clipboard(vec![
                ClipboardFormat::Text,
                ClipboardFormat::Html
            ])]
        );
        assert_eq!(clipboard.read(ClipboardFormat::Text), Ok(text("hello")));
        assert_eq!(clipboard.read(ClipboardFormat::Png), Err(CallError::NotFound));
    }

    #[test]
    fn an_unwatched_clipboard_notifies_no_one() {
        let mut clipboard = FakeClipboard::default();
        let witness = Witness::default();
        clipboard.watch(witness.boxed()).unwrap();
        clipboard.unwatch();
        clipboard.copy(vec![text("quiet")]);
        assert_eq!(witness.take(), Vec::<Seen>::new());
    }

    #[test]
    fn pasting_a_promised_format_asks_the_provider() {
        let mut clipboard = FakeClipboard::default();
        let provider = Witness::default();
        clipboard
            .promise(&[ClipboardFormat::Text], provider.boxed())
            .unwrap();
        assert_eq!(clipboard.promised(), vec![ClipboardFormat::Text]);
        assert_eq!(
            clipboard.paste(ClipboardFormat::Text),
            Ok(text("from the viewer"))
        );
        assert_eq!(clipboard.paste(ClipboardFormat::Png), Err(CallError::NotFound));
        assert_eq!(provider.take(), vec![Seen::Provided(ClipboardFormat::Text)]);
    }

    #[test]
    fn writing_replaces_contents_and_withdraws_any_promise() {
        let mut clipboard = FakeClipboard::default();
        clipboard
            .promise(&[ClipboardFormat::Text], Witness::default().boxed())
            .unwrap();
        clipboard.write(&[text("pasted fallback")]).unwrap();
        assert_eq!(clipboard.promised(), Vec::<ClipboardFormat>::new());
        assert_eq!(
            clipboard.paste(ClipboardFormat::Text),
            Ok(text("pasted fallback"))
        );
        assert_eq!(
            clipboard.calls(),
            vec![
                ClipboardCall::Promise(vec![ClipboardFormat::Text]),
                ClipboardCall::Write(vec![text("pasted fallback")]),
            ]
        );
    }
}
