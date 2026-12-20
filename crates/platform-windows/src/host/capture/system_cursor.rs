use std::ffi::c_void;

use openremote_media::{CursorPosition, CursorShape, Point, Size};
use windows::Win32::{
    Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
        GetObjectW, HBITMAP, HDC, HGDIOBJ, RGBQUAD, ReleaseDC,
    },
    UI::WindowsAndMessaging::{CURSOR_SHOWING, CURSORINFO, GetCursorInfo, GetIconInfo, HICON, ICONINFO},
};

use crate::host::cursor::{PointerImage, PointerKind, cursor_shape, position};

#[derive(Debug, Default)]
pub(super) struct SystemCursor {
    handle: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Placement {
    pub(super) display: u32,
    pub(super) origin: Point,
    pub(super) size: Size,
    pub(super) scale_milli: u32,
}

#[repr(C)]
struct DibInfo {
    header: BITMAPINFOHEADER,
    colors: [RGBQUAD; 2],
}

struct Bitmaps(ICONINFO);

impl Drop for Bitmaps {
    fn drop(&mut self) {
        for bitmap in [self.0.hbmMask, self.0.hbmColor] {
            if !bitmap.is_invalid() {
                let _deleted = unsafe { DeleteObject(HGDIOBJ(bitmap.0)) };
            }
        }
    }
}

struct ScreenDc(HDC);

impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe { ReleaseDC(None, self.0) };
    }
}

impl SystemCursor {
    pub(super) fn poll(&mut self, placement: Placement) -> (Option<CursorShape>, Option<CursorPosition>) {
        let mut info = CURSORINFO {
            cbSize: u32::try_from(size_of::<CURSORINFO>()).unwrap_or(0),
            ..CURSORINFO::default()
        };
        if unsafe { GetCursorInfo(&raw mut info) }.is_err() {
            return (None, None);
        }
        let visible = info.flags.0 & CURSOR_SHOWING.0 != 0;
        let pointer = Point {
            x: info.ptScreenPos.x,
            y: info.ptScreenPos.y,
        };
        let at = position(
            placement.display,
            pointer,
            placement.origin,
            placement.size,
            visible,
        );
        let handle = info.hCursor.0.expose_provenance();
        let shape = if visible && self.handle != Some(handle) {
            self.handle = Some(handle);
            read_shape(HICON(info.hCursor.0), placement.scale_milli)
        } else {
            None
        };
        (shape, Some(at))
    }
}

fn read_shape(icon: HICON, scale_milli: u32) -> Option<CursorShape> {
    let mut info = ICONINFO::default();
    unsafe { GetIconInfo(icon, &raw mut info) }.ok()?;
    let bitmaps = Bitmaps(info);
    let hotspot = Point {
        x: i32::try_from(bitmaps.0.xHotspot).ok()?,
        y: i32::try_from(bitmaps.0.yHotspot).ok()?,
    };
    let screen = ScreenDc(unsafe { GetDC(None) });
    let (width, mask_height) = bitmap_size(bitmaps.0.hbmMask)?;
    let mask_pitch = width.div_ceil(32) * 4;
    let mask = dib_rows(screen.0, bitmaps.0.hbmMask, width, mask_height, 1)?;
    if bitmaps.0.hbmColor.is_invalid() {
        let image = PointerImage {
            kind: PointerKind::Monochrome,
            width,
            height: mask_height,
            pitch: mask_pitch,
            data: &mask,
        };
        return cursor_shape(image, hotspot, scale_milli);
    }
    let (_, height) = bitmap_size(bitmaps.0.hbmColor)?;
    let mut color = dib_rows(screen.0, bitmaps.0.hbmColor, width, height, 32)?;
    let kind = if color.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0) {
        PointerKind::Color
    } else {
        apply_mask_as_alpha(&mut color, &mask, width, mask_pitch)?;
        PointerKind::MaskedColor
    };
    let image = PointerImage {
        kind,
        width,
        height,
        pitch: width * 4,
        data: &color,
    };
    cursor_shape(image, hotspot, scale_milli)
}

fn apply_mask_as_alpha(color: &mut [u8], mask: &[u8], width: u32, mask_pitch: u32) -> Option<()> {
    let width = usize::try_from(width).ok()?;
    let mask_pitch = usize::try_from(mask_pitch).ok()?;
    for (index, pixel) in color.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (row, column) = (index / width, index % width);
        let byte = mask.get(row * mask_pitch + column / 8)?;
        pixel[3] = if byte & (0x80 >> (column % 8)) == 0 {
            0
        } else {
            u8::MAX
        };
    }
    Some(())
}

fn bitmap_size(bitmap: HBITMAP) -> Option<(u32, u32)> {
    let mut description = BITMAP::default();
    let bytes = i32::try_from(size_of::<BITMAP>()).ok()?;
    let written = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            bytes,
            Some((&raw mut description).cast::<c_void>()),
        )
    };
    (written != 0).then_some((
        u32::try_from(description.bmWidth).ok()?,
        u32::try_from(description.bmHeight).ok()?,
    ))
}

fn dib_rows(dc: HDC, bitmap: HBITMAP, width: u32, height: u32, bits: u16) -> Option<Vec<u8>> {
    let pitch = (width * u32::from(bits)).div_ceil(32) * 4;
    let mut rows = vec![0_u8; usize::try_from(pitch * height).ok()?];
    let mut info = DibInfo {
        header: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
            biWidth: i32::try_from(width).ok()?,
            biHeight: -i32::try_from(height).ok()?,
            biPlanes: 1,
            biBitCount: bits,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        colors: [RGBQUAD::default(); 2],
    };
    let copied = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            height,
            Some(rows.as_mut_ptr().cast::<c_void>()),
            (&raw mut info).cast::<BITMAPINFO>(),
            DIB_RGB_COLORS,
        )
    };
    (copied == i32::try_from(height).ok()?).then_some(rows)
}
