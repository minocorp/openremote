use std::{ptr, ptr::NonNull, sync::Arc};

use block2::{DynBlock, RcBlock};
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSItemProvider, NSItemProviderRepresentationVisibility,
    NSProgress, NSString, NSURL,
};
use objc2_ui_kit::UIPasteboard;
use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};

use super::{FILE_URL, HTML, PNG, TEXT, promisable, type_identifier};

const ERROR_DOMAIN: &str = "ai.minocorp.openremote.clipboard";

#[derive(Debug, Clone, Copy, Default)]
pub struct PasteButtonClipboard;

impl ClipboardBackend for PasteButtonClipboard {
    fn watch(&mut self, _sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        Ok(())
    }

    fn unwatch(&mut self) {}

    fn read(&mut self, _format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        Err(CallError::Unsupported)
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
        let provider: Arc<dyn ClipboardProvider> = Arc::from(provider);
        let item = NSItemProvider::new();
        for format in promised {
            let provider = Arc::clone(&provider);
            let load = RcBlock::new(
                move |completion: NonNull<DynBlock<dyn Fn(*mut NSData, *mut NSError)>>| {
                    let completion = unsafe { completion.as_ref() };
                    if let Some(bytes) = provider.provide(format).ok().as_ref().and_then(encoded) {
                        let data = NSData::with_bytes(&bytes);
                        completion.call((Retained::as_ptr(&data).cast_mut(), ptr::null_mut()));
                    } else {
                        let error = NSError::new(0, &NSString::from_str(ERROR_DOMAIN));
                        completion.call((ptr::null_mut(), Retained::as_ptr(&error).cast_mut()));
                    }
                    ptr::null_mut::<NSProgress>()
                },
            );
            unsafe {
                item.registerDataRepresentationForTypeIdentifier_visibility_loadHandler(
                    &NSString::from_str(type_identifier(format)),
                    NSItemProviderRepresentationVisibility::All,
                    &load,
                );
            }
        }
        UIPasteboard::generalPasteboard().setItemProviders_localOnly_expirationDate(
            &NSArray::from_retained_slice(&[item]),
            false,
            None,
        );
        Ok(())
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let mut keys: Vec<Retained<NSString>> = Vec::new();
        let mut values: Vec<Retained<AnyObject>> = Vec::new();
        for item in items {
            let (kind, value): (&str, Retained<AnyObject>) = match item {
                ClipboardData::Text(text) => (TEXT, NSString::from_str(text).into()),
                ClipboardData::Html(html) => (HTML, NSString::from_str(html).into()),
                ClipboardData::Png(png) => (PNG, NSData::with_bytes(png).into()),
                ClipboardData::Files(paths) => match paths.first() {
                    Some(path) => (
                        FILE_URL,
                        NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy())).into(),
                    ),
                    None => continue,
                },
            };
            keys.push(NSString::from_str(kind));
            values.push(value);
        }
        let key_refs: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
        let value_refs: Vec<&AnyObject> = values.iter().map(|value| &**value).collect();
        let item = NSDictionary::from_slices(&key_refs, &value_refs);
        unsafe { UIPasteboard::generalPasteboard().setItems(&NSArray::from_retained_slice(&[item])) };
        Ok(())
    }
}

fn encoded(data: &ClipboardData) -> Option<Vec<u8>> {
    match data {
        ClipboardData::Text(text) | ClipboardData::Html(text) => Some(text.as_bytes().to_vec()),
        ClipboardData::Png(png) => Some(png.to_vec()),
        ClipboardData::Files(_) => None,
    }
}
