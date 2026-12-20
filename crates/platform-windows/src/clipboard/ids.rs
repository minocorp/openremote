use windows::{
    Win32::System::{
        DataExchange::RegisterClipboardFormatW,
        Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT},
    },
    core::w,
};

use super::codec::Native;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NativeIds {
    html: u32,
    png: u32,
}

impl NativeIds {
    pub(crate) fn register() -> Self {
        Self {
            html: unsafe { RegisterClipboardFormatW(w!("HTML Format")) },
            png: unsafe { RegisterClipboardFormatW(w!("PNG")) },
        }
    }

    pub(crate) fn id(self, native: Native) -> u32 {
        match native {
            Native::UnicodeText => u32::from(CF_UNICODETEXT.0),
            Native::Html => self.html,
            Native::Png => self.png,
            Native::DibV5 => u32::from(CF_DIBV5.0),
            Native::Dib => u32::from(CF_DIB.0),
            Native::HDrop => u32::from(CF_HDROP.0),
        }
    }

    pub(crate) fn native(self, id: u32) -> Option<Native> {
        Native::ALL
            .into_iter()
            .find(|&native| id != 0 && self.id(native) == id)
    }
}
