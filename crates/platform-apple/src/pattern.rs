use openremote_media::Size;

const LINE_HEIGHT: u32 = 18;
const GLYPH_HEIGHT: u32 = 14;
const CELL_WIDTH: u32 = 9;
const GLYPH_WIDTH: u32 = 7;
const BACKGROUND: [u8; 4] = [0x2a, 0x24, 0x1e, 0xff];
const PALETTE: [[u8; 4]; 5] = [
    [0xd4, 0xd4, 0xd4, 0xff],
    [0x9c, 0xdc, 0xfe, 0xff],
    [0x78, 0xc3, 0xce, 0xff],
    [0x56, 0x9c, 0xd6, 0xff],
    [0x6a, 0x99, 0x55, 0xff],
];

pub(crate) fn paint_code_screen(bytes: &mut [u8], stride: usize, size: Size, scroll: u32) {
    for (y, row) in bytes.chunks_mut(stride).take(size.h as usize).enumerate() {
        let y = u32::try_from(y).unwrap_or(u32::MAX).wrapping_add(scroll);
        for (x, pixel) in row[..size.w as usize * 4]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            pixel.copy_from_slice(&code_pixel(u32::try_from(x).unwrap_or(u32::MAX), y));
        }
    }
}

fn code_pixel(x: u32, y: u32) -> [u8; 4] {
    let line = y / LINE_HEIGHT;
    let column = x / CELL_WIDTH;
    let (glyph_x, glyph_y) = (x % CELL_WIDTH, y % LINE_HEIGHT);
    if glyph_x >= GLYPH_WIDTH || glyph_y >= GLYPH_HEIGHT {
        return BACKGROUND;
    }
    let shape = mix(u64::from(line));
    let indent = u32::try_from((shape >> 8) % 6 * 2).unwrap_or(0);
    let length = u32::try_from(shape % 90).unwrap_or(0);
    let glyph = mix((u64::from(line) << 32) | u64::from(column));
    if column < indent || column >= indent + length || glyph.is_multiple_of(6) {
        return BACKGROUND;
    }
    let bit = (glyph_y / 2) * GLYPH_WIDTH + glyph_x;
    if (glyph >> (bit % 64)) & 1 == 0 {
        return BACKGROUND;
    }
    let token = mix((u64::from(line) << 32) | u64::from(column / 5));
    PALETTE[usize::try_from(token % 5).unwrap_or(0)]
}

const fn mix(mut value: u64) -> u64 {
    value ^= value >> 33;
    value = value.wrapping_mul(0xff51_afd7_ed55_8ccd);
    value ^= value >> 33;
    value = value.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    value ^ (value >> 33)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(size: Size, scroll: u32) -> Vec<u8> {
        let stride = size.w as usize * 4;
        let mut bytes = vec![0; stride * size.h as usize];
        paint_code_screen(&mut bytes, stride, size, scroll);
        bytes
    }

    #[test]
    fn the_screen_has_both_text_and_background() {
        let bytes = painted(Size::new(320, 180), 0);
        let background = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| **pixel == BACKGROUND)
            .count();
        assert!(background > 320 * 180 / 2 && background < 320 * 180);
    }

    #[test]
    fn scrolling_moves_rows_up() {
        let size = Size::new(64, 40);
        let stride = 64 * 4;
        let still = painted(size, 0);
        let scrolled = painted(size, 4);
        assert_eq!(&scrolled[..stride * 36], &still[stride * 4..]);
    }
}
