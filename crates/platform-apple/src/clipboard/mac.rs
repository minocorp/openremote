use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, RecvTimeoutError},
    },
    thread::JoinHandle,
    time::Duration,
};

use objc2::{
    AllocAnyThread, ClassType, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, ProtocolObject},
};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardItem, NSPasteboardItemDataProvider,
    NSPasteboardURLReadingFileURLsOnlyKey, NSPasteboardWriting,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSNumber, NSObject, NSObjectProtocol, NSString, NSURL,
};
use openremote_media::{
    Bytes, CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};

use super::{
    HTML, PNG, TEXT,
    change::ChangeTracker,
    offer::{TIFF, format_of, offered_formats},
    promisable, type_identifier,
};
use crate::system;

const POLL: Duration = Duration::from_millis(250);

pub struct PasteboardClipboard {
    tracker: Arc<Mutex<ChangeTracker>>,
    watch: Option<Watch>,
    promise: Option<Retained<PromiseProvider>>,
}

unsafe impl Send for PasteboardClipboard {}

struct Watch {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "OpenRemotePasteboardPromise"]
    #[ivars = Box<dyn ClipboardProvider>]
    struct PromiseProvider;

    unsafe impl NSObjectProtocol for PromiseProvider {}

    unsafe impl NSPasteboardItemDataProvider for PromiseProvider {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide_data(&self, _pasteboard: Option<&NSPasteboard>, item: &NSPasteboardItem, kind: &NSString) {
            let Some(format) = format_of(&kind.to_string()) else {
                return;
            };
            match self.ivars().provide(format) {
                Ok(data) => fill(item, &data),
                Err(error) => tracing::warn!(?error, "could not provide promised clipboard data"),
            }
        }
    }
);

impl PromiseProvider {
    fn new(provider: Box<dyn ClipboardProvider>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(provider);
        unsafe { msg_send![super(this), init] }
    }
}

impl PasteboardClipboard {
    pub fn new() -> Self {
        Self {
            tracker: Arc::new(Mutex::new(ChangeTracker::new(
                NSPasteboard::generalPasteboard().changeCount(),
            ))),
            watch: None,
            promise: None,
        }
    }

    fn replace(
        &mut self,
        writers: &[Retained<ProtocolObject<dyn NSPasteboardWriting>>],
    ) -> Result<(), CallError> {
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        let written = pasteboard.writeObjects(&NSArray::from_retained_slice(writers));
        lock(&self.tracker).wrote(pasteboard.changeCount());
        if written {
            Ok(())
        } else {
            Err(CallError::Failed("the pasteboard refused the items".to_owned()))
        }
    }
}

impl Default for PasteboardClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for PasteboardClipboard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PasteboardClipboard")
            .field("watching", &self.watch.is_some())
            .field("promising", &self.promise.is_some())
            .finish_non_exhaustive()
    }
}

impl ClipboardBackend for PasteboardClipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        self.watch = None;
        lock(&self.tracker).wrote(NSPasteboard::generalPasteboard().changeCount());
        let tracker = Arc::clone(&self.tracker);
        let (stop, stopped) = mpsc::channel();
        let thread =
            system::spawn_interactive("openremote-clipboard", move || run(&*sink, &tracker, &stopped))
                .map_err(|_| CallError::Failed("could not start the clipboard watch".to_owned()))?;
        self.watch = Some(Watch {
            stop: Some(stop),
            thread: Some(thread),
        });
        Ok(())
    }

    fn unwatch(&mut self) {
        self.watch = None;
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        let pasteboard = NSPasteboard::generalPasteboard();
        let string = |kind: &str| {
            pasteboard
                .stringForType(&NSString::from_str(kind))
                .map(|text| text.to_string())
        };
        let data = |kind: &str| pasteboard.dataForType(&NSString::from_str(kind));
        let read = match format {
            ClipboardFormat::Text => string(TEXT).map(ClipboardData::Text),
            ClipboardFormat::Html => string(HTML).map(ClipboardData::Html),
            ClipboardFormat::Png => data(PNG)
                .or_else(|| data(TIFF).and_then(|tiff| tiff_to_png(&tiff)))
                .map(|png| ClipboardData::Png(Bytes::from(png.to_vec()))),
            ClipboardFormat::Files => Some(file_paths(&pasteboard))
                .filter(|paths| !paths.is_empty())
                .map(ClipboardData::Files),
        };
        read.ok_or(CallError::NotFound)
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        let promised = promisable(formats);
        if promised.is_empty() {
            return Err(CallError::Unsupported);
        }
        let provider = PromiseProvider::new(provider);
        let item = NSPasteboardItem::new();
        let types: Vec<Retained<NSString>> = promised
            .iter()
            .map(|format| NSString::from_str(type_identifier(*format)))
            .collect();
        if !item.setDataProvider_forTypes(
            ProtocolObject::from_ref(&*provider),
            &NSArray::from_retained_slice(&types),
        ) {
            return Err(CallError::Failed("the pasteboard refused the promise".to_owned()));
        }
        self.replace(&[ProtocolObject::from_retained(item)])?;
        self.promise = Some(provider);
        Ok(())
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let content = NSPasteboardItem::new();
        let mut files: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = Vec::new();
        for item in items {
            match item {
                ClipboardData::Files(paths) => files.extend(paths.iter().map(|path| {
                    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                    ProtocolObject::from_retained(url)
                })),
                data => fill(&content, data),
            }
        }
        let mut writers = Vec::with_capacity(files.len() + 1);
        if !content.types().is_empty() {
            writers.push(ProtocolObject::from_retained(content));
        }
        writers.extend(files);
        self.promise = None;
        self.replace(&writers)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(sink: &dyn ClipboardSink, tracker: &Mutex<ChangeTracker>, stopped: &mpsc::Receiver<()>) {
    while matches!(stopped.recv_timeout(POLL), Err(RecvTimeoutError::Timeout)) {
        let pasteboard = NSPasteboard::generalPasteboard();
        if lock(tracker).changed_by_someone_else(pasteboard.changeCount()) {
            sink.changed(formats_on(&pasteboard));
        }
    }
}

fn formats_on(pasteboard: &NSPasteboard) -> Vec<ClipboardFormat> {
    let types: Vec<String> = pasteboard.types().map_or_else(Vec::new, |types| {
        types.iter().map(|kind| kind.to_string()).collect()
    });
    offered_formats(types.iter().map(String::as_str))
}

fn fill(item: &NSPasteboardItem, data: &ClipboardData) {
    let stored = match data {
        ClipboardData::Text(text) => {
            item.setString_forType(&NSString::from_str(text), &NSString::from_str(TEXT))
        }
        ClipboardData::Html(html) => {
            item.setString_forType(&NSString::from_str(html), &NSString::from_str(HTML))
        }
        ClipboardData::Png(png) => item.setData_forType(&NSData::with_bytes(png), &NSString::from_str(PNG)),
        ClipboardData::Files(_) => true,
    };
    if !stored {
        tracing::warn!(format = ?data.format(), "the pasteboard item refused the data");
    }
}

fn file_paths(pasteboard: &NSPasteboard) -> Vec<PathBuf> {
    let classes: Retained<NSArray<AnyClass>> = NSArray::from_slice(&[NSURL::class()]);
    let only_files = NSNumber::new_bool(true);
    let options: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_slices(
        &[unsafe { NSPasteboardURLReadingFileURLsOnlyKey }],
        &[&*only_files as &AnyObject],
    );
    let objects = unsafe { pasteboard.readObjectsForClasses_options(&classes, Some(&options)) };
    objects
        .iter()
        .flat_map(|objects| objects.iter())
        .filter_map(|object| object.downcast::<NSURL>().ok())
        .filter_map(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()))
        .collect()
}

fn tiff_to_png(tiff: &NSData) -> Option<Retained<NSData>> {
    let image = NSBitmapImageRep::imageRepWithData(tiff)?;
    unsafe { image.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }
}

fn lock(tracker: &Mutex<ChangeTracker>) -> MutexGuard<'_, ChangeTracker> {
    tracker.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "replaces the contents of this Mac's clipboard"]
    fn written_text_html_and_files_read_back() {
        let mut clipboard = PasteboardClipboard::new();
        let file = PathBuf::from("/System/Library/CoreServices/SystemVersion.plist");
        clipboard
            .write(&[
                ClipboardData::Text("hello".to_owned()),
                ClipboardData::Html("<b>hello</b>".to_owned()),
                ClipboardData::Files(vec![file.clone()]),
            ])
            .unwrap();
        assert_eq!(
            clipboard.read(ClipboardFormat::Text).unwrap(),
            ClipboardData::Text("hello".to_owned())
        );
        assert_eq!(
            clipboard.read(ClipboardFormat::Html).unwrap(),
            ClipboardData::Html("<b>hello</b>".to_owned())
        );
        assert_eq!(
            clipboard.read(ClipboardFormat::Files).unwrap(),
            ClipboardData::Files(vec![file])
        );
    }

    #[test]
    #[ignore = "replaces the contents of this Mac's clipboard"]
    fn a_promise_is_fetched_only_when_pasted() {
        struct Hello;
        impl ClipboardProvider for Hello {
            fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
                assert_eq!(format, ClipboardFormat::Text);
                Ok(ClipboardData::Text("promised".to_owned()))
            }
        }
        let mut clipboard = PasteboardClipboard::new();
        clipboard
            .promise(&[ClipboardFormat::Text], Box::new(Hello))
            .unwrap();
        assert_eq!(
            formats_on(&NSPasteboard::generalPasteboard()),
            [ClipboardFormat::Text]
        );
        assert_eq!(
            clipboard.read(ClipboardFormat::Text).unwrap(),
            ClipboardData::Text("promised".to_owned())
        );
    }

    #[test]
    fn files_alone_cannot_be_promised() {
        struct Nothing;
        impl ClipboardProvider for Nothing {
            fn provide(&self, _format: ClipboardFormat) -> Result<ClipboardData, CallError> {
                Err(CallError::NotFound)
            }
        }
        let mut clipboard = PasteboardClipboard::new();
        assert_eq!(
            clipboard.promise(&[ClipboardFormat::Files], Box::new(Nothing)),
            Err(CallError::Unsupported)
        );
    }
}
