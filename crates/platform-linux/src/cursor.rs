use openremote_media::{Bytes, CursorShape, Point};
use sha2::{Digest, Sha256};

use crate::image::png_from_rgba;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteOrder {
    Bgra,
    Rgba,
    Argb,
    Abgr,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Bitmap<'a> {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) stride: usize,
    pub(crate) pixels: &'a [u8],
    pub(crate) order: ByteOrder,
}

impl Bitmap<'_> {
    pub(crate) fn rgba(&self) -> Option<Vec<u8>> {
        let row = self.width as usize * 4;
        if self.width == 0 || self.height == 0 || self.stride < row {
            return None;
        }
        let mut rgba = Vec::with_capacity(row * self.height as usize);
        for y in 0..self.height as usize {
            let start = y * self.stride;
            let line = self.pixels.get(start..start + row)?;
            for pixel in line.as_chunks::<4>().0 {
                rgba.extend_from_slice(&straight(self.reordered(*pixel)));
            }
        }
        Some(rgba)
    }

    fn reordered(&self, [a, b, c, d]: [u8; 4]) -> [u8; 4] {
        match self.order {
            ByteOrder::Rgba => [a, b, c, d],
            ByteOrder::Bgra => [c, b, a, d],
            ByteOrder::Argb => [b, c, d, a],
            ByteOrder::Abgr => [d, c, b, a],
        }
    }
}

fn straight([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    [
        unpremultiplied(r, a),
        unpremultiplied(g, a),
        unpremultiplied(b, a),
        a,
    ]
}

fn unpremultiplied(channel: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let straight = (u32::from(channel) * 255 + u32::from(alpha) / 2) / u32::from(alpha);
    u8::try_from(straight).unwrap_or(u8::MAX)
}

pub(crate) fn shape(bitmap: &Bitmap<'_>, hotspot: Point, scale_milli: u32) -> Option<CursorShape> {
    let png = png_from_rgba(bitmap.width, bitmap.height, &bitmap.rgba()?)?;
    Some(CursorShape {
        id: shape_id(&png),
        png: Bytes::from(png),
        hotspot,
        scale_milli,
    })
}

pub(crate) fn shape_id(png: &[u8]) -> u64 {
    let digest = Sha256::digest(png);
    let mut id = [0; 8];
    id.copy_from_slice(&digest[..8]);
    u64::from_le_bytes(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(pixels: &[u8], order: ByteOrder) -> Bitmap<'_> {
        Bitmap {
            width: 1,
            height: 1,
            stride: 4,
            pixels,
            order,
        }
    }

    #[test]
    fn every_byte_order_becomes_rgba() {
        let cases = [
            (ByteOrder::Rgba, [10, 20, 30, 255]),
            (ByteOrder::Bgra, [30, 20, 10, 255]),
            (ByteOrder::Argb, [255, 10, 20, 30]),
            (ByteOrder::Abgr, [255, 30, 20, 10]),
        ];
        for (order, pixel) in cases {
            assert_eq!(
                bitmap(&pixel, order).rgba(),
                Some(vec![10, 20, 30, 255]),
                "{order:?}"
            );
        }
    }

    #[test]
    fn cursor_pixels_arrive_premultiplied_and_leave_straight() {
        let cases = [
            ([64, 32, 0, 128], [128, 64, 0, 128]),
            ([0, 0, 0, 0], [0, 0, 0, 0]),
            ([255, 255, 255, 255], [255, 255, 255, 255]),
            ([200, 10, 10, 100], [255, 26, 26, 100]),
        ];
        for (pixel, straight) in cases {
            assert_eq!(bitmap(&pixel, ByteOrder::Rgba).rgba(), Some(straight.to_vec()));
        }
    }

    #[test]
    fn row_padding_is_skipped() {
        let pixels = [1, 2, 3, 255, 9, 9, 5, 6, 7, 255, 9, 9];
        let padded = Bitmap {
            width: 1,
            height: 2,
            stride: 6,
            pixels: &pixels,
            order: ByteOrder::Rgba,
        };
        assert_eq!(padded.rgba(), Some(vec![1, 2, 3, 255, 5, 6, 7, 255]));
    }

    #[test]
    fn short_or_empty_bitmaps_are_refused() {
        let short = Bitmap {
            width: 2,
            height: 2,
            stride: 8,
            pixels: &[0; 12],
            order: ByteOrder::Rgba,
        };
        assert_eq!(short.rgba(), None);
        assert_eq!(Bitmap { width: 0, ..short }.rgba(), None);
        assert_eq!(Bitmap { stride: 4, ..short }.rgba(), None);
    }

    #[test]
    fn shapes_carry_a_png_hotspot_and_a_content_id() {
        let pixels = [0, 0, 255, 255];
        let arrow = bitmap(&pixels, ByteOrder::Bgra);
        let red = shape(&arrow, Point { x: 3, y: 4 }, 2000).unwrap();
        assert_eq!(&red.png[1..4], b"PNG");
        assert_eq!(red.hotspot, Point { x: 3, y: 4 });
        assert_eq!(red.scale_milli, 2000);
        assert_eq!(red.id, shape_id(&red.png));

        let pixels = [255, 0, 0, 255];
        let blue = shape(&bitmap(&pixels, ByteOrder::Bgra), Point::default(), 1000).unwrap();
        assert_ne!(blue.id, red.id);
    }
}
