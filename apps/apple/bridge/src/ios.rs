use std::sync::Arc;

use openremote_app::Platform;
use openremote_media::ClipboardBackend;
use openremote_platform_apple::PasteButtonClipboard;

use crate::shared::Shared;
use crate::{logging, viewer};

pub(crate) fn ios_platform() -> Platform {
    logging::install();
    Platform {
        clipboard: Some(Arc::new(paste_button)),
        ..viewer::platform(&Shared::for_current_user())
    }
}

fn paste_button() -> Box<dyn ClipboardBackend> {
    Box::new(PasteButtonClipboard)
}
