use openremote_media::Size;

const LINE_HEIGHT: u32 = 18;
const CELL_WIDTH: u32 = 9;
const BACKGROUND: [u8; 4] = [0xfa, 0xfa, 0xfa, 0xff];
const INK: [[u8; 4]; 4] = [
    [0x20, 0x20, 0x20, 0xff],
    [0xc0, 0x40, 0x20, 0xff],
    [0x20, 0x80, 0x20, 0xff],
    [0x80, 0x20, 0xa0, 0xff],
];

pub(crate) fn code_screen(size: Size, scroll: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(usize::try_from(size.area()).unwrap_or(0) * 4);
    for y in 0..size.h {
        for x in 0..size.w {
            pixels.extend_from_slice(&pixel(x, y + scroll));
        }
    }
    pixels
}

fn pixel(x: u32, y: u32) -> [u8; 4] {
    let line = y / LINE_HEIGHT;
    let column = x / CELL_WIDTH;
    let (dx, dy) = (x % CELL_WIDTH, y % LINE_HEIGHT);
    let glyph = (1..CELL_WIDTH - 1).contains(&dx) && (3..LINE_HEIGHT - 3).contains(&dy);
    let written = column < line_length(line) && !hash(line, column).is_multiple_of(6);
    if glyph && written && !(dx * 3 + dy + hash(line, column)).is_multiple_of(4) {
        INK[usize::try_from(hash(column / 5, line) % 4).unwrap_or(0)]
    } else {
        BACKGROUND
    }
}

const fn line_length(line: u32) -> u32 {
    20 + hash(line, 0) % 100
}

const fn hash(a: u32, b: u32) -> u32 {
    let mixed = a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b);
    (mixed ^ (mixed >> 15)).wrapping_mul(0x2c1b_3c6d) >> 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_screen_fills_every_pixel_opaquely() {
        let size = Size::new(64, 40);
        let pixels = code_screen(size, 0);
        assert_eq!(pixels.len(), 64 * 40 * 4);
        assert!(pixels.chunks(4).all(|pixel| pixel[3] == 0xff));
        assert!(pixels.chunks(4).any(|pixel| pixel != BACKGROUND));
    }

    #[test]
    fn scrolling_moves_the_text_up_by_whole_rows() {
        let size = Size::new(32, 60);
        let still = code_screen(size, 0);
        let scrolled = code_screen(size, LINE_HEIGHT);
        let row_bytes = 32 * 4;
        let one_line = usize::try_from(LINE_HEIGHT).unwrap() * row_bytes;
        assert_eq!(&scrolled[..scrolled.len() - one_line], &still[one_line..]);
        assert_ne!(scrolled, still);
    }
}
