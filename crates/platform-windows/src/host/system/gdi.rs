use windows::{
    Win32::{
        Foundation::{COLORREF, SIZE},
        Graphics::Gdi::{
            CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateFontW, CreateSolidBrush,
            DEFAULT_CHARSET, DEFAULT_PITCH, DeleteDC, DeleteObject, FW_NORMAL, GetTextExtentPoint32W, HBRUSH,
            HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject,
        },
    },
    core::w,
};

use crate::{
    error::WindowsError,
    host::system::layout::{Extent, scale},
};

const FONT_PX: i32 = 13;

#[derive(Debug)]
pub(super) struct Font(HFONT);

impl Font {
    pub(super) fn new(dpi: u32) -> Result<Self, WindowsError> {
        let weight = i32::try_from(FW_NORMAL.0).unwrap_or_default();
        let font = unsafe {
            CreateFontW(
                -scale(FONT_PX, dpi),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                u32::from(DEFAULT_PITCH.0),
                w!("Segoe UI"),
            )
        };
        if font.is_invalid() {
            Err(WindowsError::Unavailable("the indicator font"))
        } else {
            Ok(Self(font))
        }
    }

    pub(super) fn object(&self) -> HGDIOBJ {
        self.0.into()
    }

    pub(super) fn extent(&self, text: &[u16]) -> Extent {
        let dc = unsafe { CreateCompatibleDC(None) };
        let previous = unsafe { SelectObject(dc, self.object()) };
        let mut size = SIZE::default();
        let measured = unsafe { GetTextExtentPoint32W(dc, text, &raw mut size) }.as_bool();
        unsafe {
            SelectObject(dc, previous);
            DeleteDC(dc).ok().ok();
        }
        if measured {
            Extent {
                w: size.cx,
                h: size.cy,
            }
        } else {
            Extent::default()
        }
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.object()) }.ok().ok();
    }
}

#[derive(Debug)]
pub(super) struct Brush(HBRUSH);

impl Brush {
    pub(super) fn solid(color: COLORREF) -> Self {
        Self(unsafe { CreateSolidBrush(color) })
    }

    pub(super) fn handle(&self) -> HBRUSH {
        self.0
    }

    pub(super) fn object(&self) -> HGDIOBJ {
        self.0.into()
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe { DeleteObject(self.object()) }.ok().ok();
        }
    }
}

pub(super) const fn rgb(red: u8, green: u8, blue: u8) -> COLORREF {
    COLORREF((blue as u32) << 16 | (green as u32) << 8 | red as u32)
}
