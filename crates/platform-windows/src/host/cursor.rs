use std::io::Cursor;

use openremote_media::{Bytes, CursorPosition, CursorShape, Point, Size};
use sha2::{Digest, Sha256};

const NORMALIZED_MAX: u64 = 65_535;
const OPAQUE: u8 = 0xff;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerKind {
    Monochrome,
    Color,
    MaskedColor,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PointerImage<'a> {
    pub(crate) kind: PointerKind,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pitch: u32,
    pub(crate) data: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rgba {
    pub(crate) size: Size,
    pub(crate) pixels: Vec<u8>,
}

pub(crate) fn cursor_shape(image: PointerImage<'_>, hotspot: Point, scale_milli: u32) -> Option<CursorShape> {
    let png = encode_png(&to_rgba(image)?)?;
    Some(CursorShape {
        id: shape_id(&png),
        png,
        hotspot,
        scale_milli,
    })
}

pub(crate) fn to_rgba(image: PointerImage<'_>) -> Option<Rgba> {
    match image.kind {
        PointerKind::Monochrome => monochrome(image),
        PointerKind::Color => color(image, |[blue, green, red, alpha]| [red, green, blue, alpha]),
        PointerKind::MaskedColor => color(image, |[blue, green, red, mask]| {
            match (mask, [red, green, blue]) {
                (0, rgb) => [rgb[0], rgb[1], rgb[2], OPAQUE],
                (_, [0, 0, 0]) => [0, 0, 0, 0],
                (_, rgb) => [rgb[0], rgb[1], rgb[2], OPAQUE],
            }
        }),
    }
}

fn color(image: PointerImage<'_>, convert: impl Fn([u8; 4]) -> [u8; 4]) -> Option<Rgba> {
    let size = Size::new(image.width, image.height);
    let mut pixels = Vec::with_capacity(pixel_count(size)? * 4);
    for row in rows(image, image.height)? {
        let row = row.get(..usize::try_from(image.width).ok()? * 4)?;
        for pixel in row.as_chunks::<4>().0 {
            pixels.extend_from_slice(&convert(*pixel));
        }
    }
    Some(Rgba { size, pixels })
}

fn monochrome(image: PointerImage<'_>) -> Option<Rgba> {
    let height = image.height / 2;
    let size = Size::new(image.width, height);
    let all: Vec<&[u8]> = rows(image, height * 2)?.collect();
    let (and_rows, xor_rows) = all.split_at(usize::try_from(height).ok()?);
    let mut pixels = Vec::with_capacity(pixel_count(size)? * 4);
    for (and_row, xor_row) in and_rows.iter().zip(xor_rows) {
        for x in 0..usize::try_from(image.width).ok()? {
            pixels.extend_from_slice(&monochrome_pixel(bit(and_row, x)?, bit(xor_row, x)?));
        }
    }
    Some(Rgba { size, pixels })
}

const fn monochrome_pixel(and: bool, xor: bool) -> [u8; 4] {
    match (and, xor) {
        (true, false) => [0, 0, 0, 0],
        (false, false) | (true, true) => [0, 0, 0, OPAQUE],
        (false, true) => [OPAQUE, OPAQUE, OPAQUE, OPAQUE],
    }
}

fn bit(row: &[u8], x: usize) -> Option<bool> {
    row.get(x / 8).map(|byte| byte & (0x80 >> (x % 8)) != 0)
}

fn rows(image: PointerImage<'_>, count: u32) -> Option<impl Iterator<Item = &[u8]>> {
    let pitch = usize::try_from(image.pitch).ok()?;
    let needed = pitch.checked_mul(usize::try_from(count).ok()?)?;
    if pitch == 0 || image.data.len() < needed {
        return None;
    }
    Some(image.data[..needed].chunks_exact(pitch))
}

fn pixel_count(size: Size) -> Option<usize> {
    usize::try_from(size.area()).ok().filter(|count| *count > 0)
}

pub(crate) fn encode_png(image: &Rgba) -> Option<Bytes> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(Cursor::new(&mut png), image.size.w, image.size.h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&image.pixels).ok()?;
    writer.finish().ok()?;
    Some(Bytes::from(png))
}

pub(crate) fn shape_id(png: &[u8]) -> u64 {
    let digest = Sha256::digest(png);
    let mut id = [0; 8];
    id.copy_from_slice(&digest[..8]);
    u64::from_le_bytes(id)
}

#[derive(Debug, Default)]
pub(crate) struct CursorTracker {
    shape: Option<u64>,
    position: Option<CursorPosition>,
}

impl CursorTracker {
    pub(crate) fn shape_changed(&mut self, id: u64) -> bool {
        self.shape.replace(id) != Some(id)
    }

    pub(crate) fn moved(&mut self, position: CursorPosition) -> bool {
        self.position.replace(position) != Some(position)
    }

    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }
}

pub(crate) fn position(
    display: u32,
    pointer: Point,
    origin: Point,
    size: Size,
    visible: bool,
) -> CursorPosition {
    let x = i64::from(pointer.x) - i64::from(origin.x);
    let y = i64::from(pointer.y) - i64::from(origin.y);
    let inside = x >= 0 && y >= 0 && x < i64::from(size.w) && y < i64::from(size.h);
    CursorPosition {
        display,
        x: normalized(x, size.w),
        y: normalized(y, size.h),
        visible: visible && inside,
    }
}

fn normalized(offset: i64, extent: u32) -> u16 {
    let Ok(offset) = u64::try_from(offset) else {
        return 0;
    };
    let last = u64::from(extent.saturating_sub(1));
    if last == 0 {
        return 0;
    }
    let scaled = (offset.min(last) * NORMALIZED_MAX + last / 2) / last;
    u16::try_from(scaled).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(png: &[u8]) -> Rgba {
        let decoder = png::Decoder::new(Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        pixels.truncate(info.buffer_size());
        Rgba {
            size: Size::new(info.width, info.height),
            pixels,
        }
    }

    #[test]
    fn monochrome_masks_become_transparent_black_white_or_inverted_black() {
        let data = [0b1010_0000, 0b0110_0000];
        let image = PointerImage {
            kind: PointerKind::Monochrome,
            width: 4,
            height: 2,
            pitch: 1,
            data: &data,
        };
        let rgba = to_rgba(image).unwrap();
        assert_eq!(rgba.size, Size::new(4, 1));
        assert_eq!(
            rgba.pixels.chunks(4).collect::<Vec<_>>(),
            [
                &[0, 0, 0, 0][..],
                &[255, 255, 255, 255],
                &[0, 0, 0, 255],
                &[0, 0, 0, 255]
            ]
        );
    }

    #[test]
    fn color_pointers_swap_blue_and_red_and_keep_alpha() {
        let data = [1, 2, 3, 4, 5, 6, 7, 8, 99, 99];
        let image = PointerImage {
            kind: PointerKind::Color,
            width: 2,
            height: 1,
            pitch: 10,
            data: &data,
        };
        assert_eq!(to_rgba(image).unwrap().pixels, [3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn masked_color_pointers_are_opaque_where_unmasked_and_clear_where_they_xor_black() {
        let data = [10, 20, 30, 0, 0, 0, 0, 255, 40, 50, 60, 255];
        let image = PointerImage {
            kind: PointerKind::MaskedColor,
            width: 3,
            height: 1,
            pitch: 12,
            data: &data,
        };
        assert_eq!(
            to_rgba(image).unwrap().pixels,
            [30, 20, 10, 255, 0, 0, 0, 0, 60, 50, 40, 255]
        );
    }

    #[test]
    fn truncated_or_empty_pointer_data_is_rejected() {
        let short = PointerImage {
            kind: PointerKind::Color,
            width: 2,
            height: 2,
            pitch: 8,
            data: &[0; 12],
        };
        let empty = PointerImage {
            kind: PointerKind::Monochrome,
            width: 0,
            height: 0,
            pitch: 0,
            data: &[],
        };
        assert_eq!(to_rgba(short), None);
        assert_eq!(to_rgba(empty), None);
    }

    #[test]
    fn a_cursor_shape_is_a_png_named_by_its_content() {
        let data = [0, 0, 255, 255, 255, 0, 0, 128];
        let image = PointerImage {
            kind: PointerKind::Color,
            width: 2,
            height: 1,
            pitch: 8,
            data: &data,
        };
        let shape = cursor_shape(image, Point { x: 1, y: 0 }, 1500).unwrap();
        assert_eq!(decode(&shape.png), to_rgba(image).unwrap());
        assert_eq!(shape.id, shape_id(&shape.png));
        assert_eq!((shape.hotspot, shape.scale_milli), (Point { x: 1, y: 0 }, 1500));
        let other = cursor_shape(
            PointerImage {
                data: &[0; 8],
                ..image
            },
            Point::default(),
            1000,
        )
        .unwrap();
        assert_ne!(other.id, shape.id);
    }

    #[test]
    fn the_tracker_reports_only_new_shapes_and_new_positions() {
        let mut tracker = CursorTracker::default();
        let here = CursorPosition {
            display: 1,
            x: 5,
            y: 6,
            visible: true,
        };
        assert!(tracker.shape_changed(7));
        assert!(!tracker.shape_changed(7));
        assert!(tracker.shape_changed(8));
        assert!(tracker.moved(here));
        assert!(!tracker.moved(here));
        assert!(tracker.moved(CursorPosition {
            visible: false,
            ..here
        }));
        tracker.forget();
        assert!(tracker.shape_changed(8));
        assert!(tracker.moved(here));
    }

    #[test]
    fn positions_are_normalised_over_the_display_and_hidden_outside_it() {
        let origin = Point { x: -1920, y: 0 };
        let size = Size::new(1920, 1080);
        let at = |x, y| position(2, Point { x, y }, origin, size, true);
        assert_eq!(
            at(-1920, 0),
            CursorPosition {
                display: 2,
                x: 0,
                y: 0,
                visible: true
            }
        );
        assert_eq!(
            at(-1, 1079),
            CursorPosition {
                display: 2,
                x: 65_535,
                y: 65_535,
                visible: true
            }
        );
        assert_eq!(at(-960, 540).x, 32_785);
        assert_eq!(
            at(10, 10),
            CursorPosition {
                display: 2,
                x: 65_535,
                y: 607,
                visible: false
            }
        );
        assert!(!position(2, Point { x: -5, y: 5 }, origin, size, false).visible);
    }
}
