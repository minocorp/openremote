use openremote_media::DisplaySink;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::WindowsAndMessaging::{WM_DISPLAYCHANGE, WM_DPICHANGED, WM_SETTINGCHANGE},
};

use super::{active, changes::ChangeFilter};
use crate::{
    error::WindowsError,
    win::window::{WindowHandler, WindowStyle, WindowThread},
};

struct DisplayWatcher {
    sink: Box<dyn DisplaySink>,
    filter: ChangeFilter,
}

impl WindowHandler for DisplayWatcher {
    fn message(&mut self, _hwnd: HWND, message: u32, _wparam: WPARAM, _lparam: LPARAM) -> Option<LRESULT> {
        if matches!(message, WM_DISPLAYCHANGE | WM_SETTINGCHANGE | WM_DPICHANGED) {
            self.refresh();
        }
        None
    }
}

impl DisplayWatcher {
    fn refresh(&mut self) {
        match active::displays() {
            Ok(displays) => {
                if let Some(changed) = self.filter.offer(displays) {
                    self.sink.changed(changed);
                }
            }
            Err(error) => tracing::debug!(%error, "could not read the display configuration after a change"),
        }
    }
}

pub(crate) fn spawn(sink: Box<dyn DisplaySink>) -> Result<WindowThread, WindowsError> {
    WindowThread::spawn("openremote-displays", WindowStyle::HIDDEN, move || {
        Ok(DisplayWatcher {
            filter: ChangeFilter::new(active::current()),
            sink,
        })
    })
}
