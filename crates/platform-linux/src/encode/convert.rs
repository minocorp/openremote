use openremote_media::{Rect, Size};

use crate::{
    error::LinuxError,
    frame::{ABGR8888, ARGB8888, XBGR8888, XRGB8888},
};

const BYTES_PER_PIXEL: usize = 4;
const OPAQUE: u8 = 0xff;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ByteOrder {
    BlueFirst,
    RedFirst,
}

impl ByteOrder {
    const fn of(fourcc: u32) -> Option<Self> {
        match fourcc {
            XRGB8888 | ARGB8888 => Some(Self::BlueFirst),
            XBGR8888 | ABGR8888 => Some(Self::RedFirst),
            _ => None,
        }
    }

    const fn rgba(self, pixel: [u8; 4]) -> [u8; 4] {
        match self {
            Self::BlueFirst => [pixel[2], pixel[1], pixel[0], OPAQUE],
            Self::RedFirst => [pixel[0], pixel[1], pixel[2], OPAQUE],
        }
    }
}

pub(super) fn index(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

pub(super) fn ensure_inside(rect: Rect, size: Size) -> Result<(), LinuxError> {
    let inside = rect.w > 0
        && rect.h > 0
        && u64::from(rect.x) + u64::from(rect.w) <= u64::from(size.w)
        && u64::from(rect.y) + u64::from(rect.h) <= u64::from(size.h);
    if inside {
        Ok(())
    } else {
        Err(LinuxError::failed(
            "reading pixels",
            "the rectangle lies outside the frame",
        ))
    }
}

pub(super) fn rgba_region(
    fourcc: u32,
    stride: usize,
    data: &[u8],
    rect: Rect,
) -> Result<Vec<u8>, LinuxError> {
    let order = ByteOrder::of(fourcc).ok_or(LinuxError::Unavailable("this pixel format"))?;
    let (x, y, width, height) = (index(rect.x), index(rect.y), index(rect.w), index(rect.h));
    let row_bytes = width.saturating_mul(BYTES_PER_PIXEL);
    let mut out = Vec::with_capacity(row_bytes.saturating_mul(height));
    for row in y..y.saturating_add(height) {
        let start = row
            .saturating_mul(stride)
            .saturating_add(x.saturating_mul(BYTES_PER_PIXEL));
        let source = data
            .get(start..start.saturating_add(row_bytes))
            .ok_or_else(|| LinuxError::failed("reading pixels", "the rectangle lies outside the frame"))?;
        let (pixels, _) = source.as_chunks::<BYTES_PER_PIXEL>();
        for pixel in pixels {
            out.extend_from_slice(&order.rgba(*pixel));
        }
    }
    Ok(out)
}

pub(super) fn copy_rows(
    source: &[u8],
    source_stride: usize,
    target: &mut [u8],
    target_stride: usize,
    row_bytes: usize,
    opaque: bool,
) {
    let rows = source
        .chunks(source_stride.max(1))
        .zip(target.chunks_mut(target_stride.max(1)));
    for (from, to) in rows {
        let count = row_bytes.min(from.len()).min(to.len());
        to[..count].copy_from_slice(&from[..count]);
        if opaque {
            let (pixels, _) = to[..count].as_chunks_mut::<BYTES_PER_PIXEL>();
            for pixel in pixels {
                pixel[3] = OPAQUE;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bgra_frame() -> Vec<u8> {
        let mut data = Vec::new();
        for row in 0..3u8 {
            for column in 0..4u8 {
                data.extend_from_slice(&[column, row, 9, 0]);
            }
            data.extend_from_slice(&[0xee; 4]);
        }
        data
    }

    #[test]
    fn a_blue_first_frame_is_cut_into_straight_rgba_with_full_alpha() {
        let region = rgba_region(XRGB8888, 20, &bgra_frame(), Rect::new(1, 1, 2, 2)).unwrap();
        assert_eq!(
            region,
            vec![9, 1, 1, 255, 9, 1, 2, 255, 9, 2, 1, 255, 9, 2, 2, 255]
        );
    }

    #[test]
    fn a_red_first_frame_keeps_its_channel_order() {
        let data = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(
            rgba_region(ABGR8888, 8, &data, Rect::new(0, 0, 2, 1)).unwrap(),
            vec![1, 2, 3, 255, 5, 6, 7, 255]
        );
    }

    #[test]
    fn a_rectangle_outside_the_frame_is_an_error_and_not_a_panic() {
        assert!(rgba_region(ARGB8888, 20, &bgra_frame(), Rect::new(0, 2, 4, 2)).is_err());
        assert!(rgba_region(ARGB8888, 20, &bgra_frame(), Rect::new(u32::MAX, 0, 1, 1)).is_err());
    }

    #[test]
    fn only_non_empty_rectangles_inside_the_frame_are_accepted() {
        let size = Size::new(100, 50);
        assert!(ensure_inside(Rect::new(0, 0, 100, 50), size).is_ok());
        assert!(ensure_inside(Rect::new(99, 49, 1, 1), size).is_ok());
        assert!(ensure_inside(Rect::new(99, 49, 2, 1), size).is_err());
        assert!(ensure_inside(Rect::new(0, 0, 0, 10), size).is_err());
        assert!(ensure_inside(Rect::new(u32::MAX, 0, u32::MAX, 1), size).is_err());
    }

    #[test]
    fn unknown_pixel_formats_are_refused() {
        assert!(matches!(
            rgba_region(0x3231_564e, 8, &[0; 8], Rect::new(0, 0, 1, 1)),
            Err(LinuxError::Unavailable(_))
        ));
    }

    #[test]
    fn rows_are_copied_between_different_strides() {
        let source = [1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0];
        let mut target = [9; 16];
        copy_rows(&source, 6, &mut target, 8, 4, false);
        assert_eq!(target, [1, 2, 3, 4, 9, 9, 9, 9, 5, 6, 7, 8, 9, 9, 9, 9]);
    }

    #[test]
    fn opaque_copies_force_the_alpha_byte() {
        let source = [1, 2, 3, 0, 4, 5, 6, 0];
        let mut target = [0; 8];
        copy_rows(&source, 8, &mut target, 8, 8, true);
        assert_eq!(target, [1, 2, 3, 255, 4, 5, 6, 255]);
    }
}
