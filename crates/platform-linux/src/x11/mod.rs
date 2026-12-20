mod capture;
mod clipboard;
mod connection;
mod display;
mod grab;
mod input;
#[cfg(test)]
mod live;
mod monitors;
mod pacing;

use openremote_media::{ClipboardBackend, DisplayBackend, InputBackend};

use crate::{capture::CaptureSource, error::LinuxError};

pub(crate) struct X11Backends {
    pub(crate) capture: Box<dyn CaptureSource>,
    pub(crate) input: Box<dyn InputBackend>,
    pub(crate) displays: Box<dyn DisplayBackend>,
    pub(crate) clipboard: Box<dyn ClipboardBackend>,
}

pub(crate) fn open() -> Result<X11Backends, LinuxError> {
    Ok(X11Backends {
        capture: Box::new(capture::X11Capture::new()?),
        input: Box::new(input::X11Input::new()?),
        displays: Box::new(display::X11Displays::new()?),
        clipboard: Box::new(clipboard::X11Clipboard::new()?),
    })
}
