use std::io::Cursor;

use png::{BitDepth, ColorType, Decoder, Encoder, Transformations};

use super::little_endian::{i32_at, u16_at, u32_at};

const INFO_HEADER_LEN: usize = 40;
const V3_HEADER_LEN: usize = 56;
const V5_HEADER_LEN: u32 = 124;
const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;
const LCS_SRGB: u32 = 0x7352_4742;
const LCS_GM_IMAGES: u32 = 4;
const OPAQUE: u8 = u8::MAX;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rgba {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Masks {
    red: u32,
    green: u32,
    blue: u32,
    alpha: u32,
}

impl Masks {
    const BGRX: Self = Self {
        red: 0x00ff_0000,
        green: 0x0000_ff00,
        blue: 0x0000_00ff,
        alpha: 0,
    };
    const BGRA: Self = Self {
        alpha: 0xff00_0000,
        ..Self::BGRX
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    width: usize,
    height: usize,
    top_down: bool,
    bytes_per_pixel: usize,
    masks: Masks,
    offset: usize,
}

pub(crate) fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    encode_png(&decode_dib(dib)?)
}

pub(crate) fn png_to_dibv5(png: &[u8]) -> Option<Vec<u8>> {
    encode_dibv5(&decode_png(png)?)
}

fn layout(dib: &[u8]) -> Option<Layout> {
    let header_len = usize::try_from(u32_at(dib, 0)?).ok()?;
    if header_len < INFO_HEADER_LEN {
        return None;
    }
    let width = usize::try_from(i32_at(dib, 4)?).ok().filter(|&width| width > 0)?;
    let height = i32_at(dib, 8)?;
    let bits = u16_at(dib, 14)?;
    let colors = usize::try_from(u32_at(dib, 32)?).ok()?;
    let (masks, external_masks) = match (u32_at(dib, 16)?, bits) {
        (BI_RGB, 24 | 32) => (Masks::BGRX, 0),
        (BI_BITFIELDS, 32) => {
            let alpha = if header_len >= V3_HEADER_LEN {
                u32_at(dib, 52)?
            } else {
                0
            };
            let masks = Masks {
                red: u32_at(dib, 40)?,
                green: u32_at(dib, 44)?,
                blue: u32_at(dib, 48)?,
                alpha,
            };
            (masks, if header_len == INFO_HEADER_LEN { 12 } else { 0 })
        }
        _ => return None,
    };
    Some(Layout {
        width,
        height: usize::try_from(height.unsigned_abs())
            .ok()
            .filter(|&height| height > 0)?,
        top_down: height < 0,
        bytes_per_pixel: usize::from(bits / 8),
        masks,
        offset: header_len + external_masks + colors.checked_mul(4)?,
    })
}

fn decode_dib(dib: &[u8]) -> Option<Rgba> {
    let layout = layout(dib)?;
    let row_len = layout.width.checked_mul(layout.bytes_per_pixel)?;
    let stride = row_len.div_ceil(4) * 4;
    let data = dib.get(layout.offset..layout.offset.checked_add(stride.checked_mul(layout.height)?)?)?;
    let mut pixels = Vec::with_capacity(layout.width * layout.height * 4);
    for row in 0..layout.height {
        let source = if layout.top_down {
            row
        } else {
            layout.height - 1 - row
        };
        let line = &data[source * stride..][..row_len];
        for pixel in line.chunks_exact(layout.bytes_per_pixel) {
            let value = pixel
                .iter()
                .rev()
                .fold(0_u32, |value, &byte| value << 8 | u32::from(byte));
            let masks = layout.masks;
            let alpha = if masks.alpha == 0 {
                OPAQUE
            } else {
                channel(value, masks.alpha)
            };
            pixels.extend([
                channel(value, masks.red),
                channel(value, masks.green),
                channel(value, masks.blue),
                alpha,
            ]);
        }
    }
    if pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
        pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|pixel| pixel[3] = OPAQUE);
    }
    Some(Rgba {
        width: u32::try_from(layout.width).ok()?,
        height: u32::try_from(layout.height).ok()?,
        pixels,
    })
}

fn channel(value: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let level = u64::from((value & mask) >> shift);
    let full = u64::from(mask >> shift);
    u8::try_from(level * u64::from(u8::MAX) / full).unwrap_or(u8::MAX)
}

fn encode_dibv5(image: &Rgba) -> Option<Vec<u8>> {
    let row_len = usize::try_from(image.width).ok()?.checked_mul(4)?;
    let size = u32::try_from(image.pixels.len()).ok()?;
    let mut dib = Vec::with_capacity(image.pixels.len() + 124);
    dib.extend(V5_HEADER_LEN.to_le_bytes());
    dib.extend(i32::try_from(image.width).ok()?.to_le_bytes());
    dib.extend(i32::try_from(image.height).ok()?.to_le_bytes());
    dib.extend(1_u16.to_le_bytes());
    dib.extend(32_u16.to_le_bytes());
    dib.extend(BI_BITFIELDS.to_le_bytes());
    dib.extend(size.to_le_bytes());
    dib.extend([0; 16]);
    let masks = Masks::BGRA;
    for mask in [masks.red, masks.green, masks.blue, masks.alpha, LCS_SRGB] {
        dib.extend(mask.to_le_bytes());
    }
    dib.extend([0; 48]);
    dib.extend(LCS_GM_IMAGES.to_le_bytes());
    dib.extend([0; 12]);
    for row in image.pixels.chunks_exact(row_len.max(1)).rev() {
        for &[red, green, blue, alpha] in row.as_chunks::<4>().0 {
            dib.extend([blue, green, red, alpha]);
        }
    }
    Some(dib)
}

fn decode_png(bytes: &[u8]) -> Option<Rgba> {
    let mut decoder = Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(info.buffer_size());
    let pixels = match info.color_type {
        ColorType::Rgba => buffer,
        ColorType::Rgb => buffer
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[red, green, blue]| [red, green, blue, OPAQUE])
            .collect(),
        ColorType::GrayscaleAlpha => buffer
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[gray, alpha]| [gray, gray, gray, alpha])
            .collect(),
        ColorType::Grayscale => buffer
            .iter()
            .flat_map(|&gray| [gray, gray, gray, OPAQUE])
            .collect(),
        ColorType::Indexed => return None,
    };
    Some(Rgba {
        width: info.width,
        height: info.height,
        pixels,
    })
}

fn encode_png(image: &Rgba) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = Encoder::new(&mut png, image.width, image.height);
    encoder.set_color(ColorType::Rgba);
    encoder.set_depth(BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&image.pixels).ok()?;
    writer.finish().ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> Rgba {
        Rgba {
            width,
            height,
            pixels: pixels.concat(),
        }
    }

    fn info_header(width: i32, height: i32, bits: u16, compression: u32) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend(40_u32.to_le_bytes());
        header.extend(width.to_le_bytes());
        header.extend(height.to_le_bytes());
        header.extend(1_u16.to_le_bytes());
        header.extend(bits.to_le_bytes());
        header.extend(compression.to_le_bytes());
        header.extend([0; 20]);
        header
    }

    fn png(color: ColorType, width: u32, height: u32, data: &[u8]) -> Vec<u8> {
        let mut png = Vec::new();
        let mut encoder = Encoder::new(&mut png, width, height);
        encoder.set_color(color);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
        writer.finish().unwrap();
        png
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const HALF_WHITE: [u8; 4] = [255, 255, 255, 128];

    #[test]
    fn a_bottom_up_24_bit_bitmap_with_row_padding_reads_top_row_first() {
        let mut dib = info_header(1, 2, 24, BI_RGB);
        dib.extend([255, 0, 0, 0]);
        dib.extend([0, 0, 255, 0]);
        assert_eq!(decode_dib(&dib), Some(image(1, 2, &[RED, BLUE])));
    }

    #[test]
    fn a_top_down_bitfields_bitmap_takes_its_masks_after_a_short_header() {
        let mut dib = info_header(2, -1, 32, BI_BITFIELDS);
        for mask in [0x0000_00ff_u32, 0x0000_ff00, 0x00ff_0000] {
            dib.extend(mask.to_le_bytes());
        }
        dib.extend([255, 0, 0, 0, 0, 255, 0, 0]);
        assert_eq!(decode_dib(&dib), Some(image(2, 1, &[RED, GREEN])));
    }

    #[test]
    fn a_32_bit_bitmap_with_an_empty_alpha_channel_is_opaque() {
        let mut dib = info_header(1, 1, 32, BI_RGB);
        dib.extend([0, 255, 0, 0]);
        assert_eq!(decode_dib(&dib), Some(image(1, 1, &[GREEN])));
    }

    #[test]
    fn a_v5_bitmap_round_trips_with_its_alpha() {
        let original = image(2, 2, &[RED, GREEN, BLUE, HALF_WHITE]);
        let dib = encode_dibv5(&original).unwrap();
        assert_eq!(dib.len(), 124 + 16);
        assert_eq!(u32_at(&dib, 0), Some(124));
        assert_eq!(i32_at(&dib, 8), Some(2));
        assert_eq!(&dib[124..128], [255, 0, 0, 255]);
        assert_eq!(decode_dib(&dib), Some(original));
    }

    #[test]
    fn a_color_table_is_skipped_before_the_pixels() {
        let mut dib = info_header(1, 1, 24, BI_RGB);
        dib[32] = 2;
        dib.extend([0xaa; 8]);
        dib.extend([0, 0, 255, 0]);
        assert_eq!(decode_dib(&dib), Some(image(1, 1, &[RED])));
    }

    #[test]
    fn unsupported_or_truncated_bitmaps_are_refused() {
        let mut truncated = info_header(4, 4, 32, BI_RGB);
        truncated.extend([0; 8]);
        let cases = [
            info_header(1, 1, 8, BI_RGB),
            info_header(1, 1, 16, BI_BITFIELDS),
            info_header(1, 1, 32, 1),
            info_header(0, 1, 32, BI_RGB),
            info_header(1, 0, 32, BI_RGB),
            truncated,
            vec![12, 0, 0, 0],
        ];
        for dib in cases {
            assert_eq!(decode_dib(&dib), None, "{dib:?}");
        }
    }

    #[test]
    fn narrow_masks_are_scaled_to_eight_bits() {
        let cases = [
            (0x1f, 0x1f, 255),
            (0x10, 0x1f, 131),
            (0, 0x1f, 0),
            (0xff00, 0xff00, 255),
            (5, 0, 0),
        ];
        for (value, mask, level) in cases {
            assert_eq!(channel(value, mask), level, "{value:#x} under {mask:#x}");
        }
    }

    #[test]
    fn pngs_of_every_color_type_become_rgba() {
        let cases = [
            (png(ColorType::Rgba, 1, 1, &HALF_WHITE), HALF_WHITE),
            (png(ColorType::Rgb, 1, 1, &[0, 0, 255]), BLUE),
            (png(ColorType::GrayscaleAlpha, 1, 1, &[255, 128]), HALF_WHITE),
            (png(ColorType::Grayscale, 1, 1, &[255]), [255, 255, 255, 255]),
        ];
        for (bytes, pixel) in cases {
            assert_eq!(decode_png(&bytes), Some(image(1, 1, &[pixel])));
        }
        assert_eq!(decode_png(b"not a png"), None);
    }

    #[test]
    fn bitmaps_and_pngs_convert_both_ways() {
        let original = image(2, 1, &[RED, HALF_WHITE]);
        let png = encode_png(&original).unwrap();
        let dib = png_to_dibv5(&png).unwrap();
        assert_eq!(decode_png(&dib_to_png(&dib).unwrap()), Some(original));
        assert_eq!(png_to_dibv5(b"junk"), None);
        assert_eq!(dib_to_png(b"junk"), None);
    }
}
