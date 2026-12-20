use openremote_app::ClipboardFactory;
use openremote_media::ClipboardBackend;
use openremote_platform_windows::WindowsClipboardBackend;

use crate::unavailable::NoClipboard;

#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowsClipboards;

impl ClipboardFactory for WindowsClipboards {
    fn open(&self) -> Box<dyn ClipboardBackend> {
        match WindowsClipboardBackend::new() {
            Ok(backend) => Box::new(backend),
            Err(_) => Box::new(NoClipboard),
        }
    }
}
