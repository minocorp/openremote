use std::sync::Arc;

use gtk4::gdk::{self, subclass::prelude::*};
use gtk4::gio::{self, prelude::*};
use gtk4::glib;
use openremote_media::{CallError, ClipboardData, ClipboardFormat, ClipboardProvider};

use crate::mime::encode;

struct Offer {
    owner: u64,
    mimes: Vec<&'static str>,
    provider: Arc<dyn ClipboardProvider>,
}

mod imp {
    use std::cell::OnceCell;
    use std::future::Future;
    use std::pin::Pin;

    use gtk4::gdk::{self, subclass::prelude::*};
    use gtk4::{gio, glib};

    use super::{Offer, deliver};
    use crate::mime::format_for_mime;

    #[derive(Default)]
    pub(crate) struct Offering {
        pub(super) offer: OnceCell<Offer>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Offering {
        const NAME: &'static str = "OpenRemoteClipboardOffering";
        type Type = super::Offering;
        type ParentType = gdk::ContentProvider;
    }

    impl ObjectImpl for Offering {}

    impl ContentProviderImpl for Offering {
        fn formats(&self) -> gdk::ContentFormats {
            let mimes = self.offer.get().map_or_default(|offer| offer.mimes.as_slice());
            gdk::ContentFormats::new(mimes)
        }

        fn write_mime_type_future(
            &self,
            mime_type: &str,
            stream: &gio::OutputStream,
            io_priority: glib::Priority,
        ) -> Pin<Box<dyn Future<Output = Result<(), glib::Error>> + 'static>> {
            let provider = self.offer.get().map(|offer| offer.provider.clone());
            Box::pin(deliver(
                provider,
                format_for_mime(mime_type),
                stream.clone(),
                io_priority,
            ))
        }
    }
}

glib::wrapper! {
    pub(crate) struct Offering(ObjectSubclass<imp::Offering>) @extends gdk::ContentProvider;
}

impl Offering {
    pub(super) fn new(owner: u64, mimes: Vec<&'static str>, provider: Arc<dyn ClipboardProvider>) -> Self {
        let offering: Self = glib::Object::new();
        let _ = offering.imp().offer.set(Offer {
            owner,
            mimes,
            provider,
        });
        offering
    }

    pub(super) fn owner(&self) -> Option<u64> {
        self.imp().offer.get().map(|offer| offer.owner)
    }
}

async fn deliver(
    provider: Option<Arc<dyn ClipboardProvider>>,
    format: Option<ClipboardFormat>,
    stream: gio::OutputStream,
    io_priority: glib::Priority,
) -> Result<(), glib::Error> {
    let (Some(provider), Some(format)) = (provider, format) else {
        return Err(glib::Error::new(
            gio::IOErrorEnum::NotSupported,
            "this format is not on offer",
        ));
    };
    let answer = gio::spawn_blocking(move || provider.provide(format))
        .await
        .map_err(|_| glib::Error::new(gio::IOErrorEnum::Failed, "the clipboard provider panicked"))?;
    let bytes = payload(format, answer)
        .map_err(|error| glib::Error::new(gio::IOErrorEnum::Failed, &error.to_string()))?;
    let (_, _, partial) = stream
        .write_all_future(bytes, io_priority)
        .await
        .map_err(|(_, error)| error)?;
    partial.map_or(Ok(()), Err)
}

fn payload(
    format: ClipboardFormat,
    provided: Result<ClipboardData, CallError>,
) -> Result<Vec<u8>, CallError> {
    let data = provided?;
    if data.format() == format {
        Ok(encode(&data))
    } else {
        Err(CallError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn provided_data_is_encoded_for_the_mime_type_that_was_asked_for() {
        let cases = [
            (
                ClipboardData::Text("안녕 hello".to_owned()),
                "안녕 hello".as_bytes().to_vec(),
            ),
            (ClipboardData::Html("<b>hi</b>".to_owned()), b"<b>hi</b>".to_vec()),
            (
                ClipboardData::Png(vec![0x89, b'P', b'N', b'G'].into()),
                vec![0x89, b'P', b'N', b'G'],
            ),
            (
                ClipboardData::Files(vec![PathBuf::from("/home/alice/a b.txt")]),
                b"file:///home/alice/a%20b.txt\r\n".to_vec(),
            ),
        ];
        for (data, bytes) in cases {
            assert_eq!(payload(data.format(), Ok(data.clone())), Ok(bytes), "{data:?}");
        }
    }

    #[test]
    fn data_of_another_format_than_asked_for_is_not_found() {
        assert_eq!(
            payload(ClipboardFormat::Png, Ok(ClipboardData::Text("hello".to_owned()))),
            Err(CallError::NotFound)
        );
    }

    #[test]
    fn a_provider_failure_reaches_the_pasting_program() {
        assert_eq!(
            payload(ClipboardFormat::Text, Err(CallError::TimedOut)),
            Err(CallError::TimedOut)
        );
    }
}
