use openremote_media::Size;

const PITCH_ALIGNMENT: u32 = 256;

pub(crate) fn row_pitch(width: u32) -> u32 {
    width.saturating_mul(4).next_multiple_of(PITCH_ALIGNMENT)
}

pub(crate) fn png_from_bgra(size: Size, pitch: usize, bgra: &[u8]) -> Option<Vec<u8>> {
    let row = size.w as usize * 4;
    if row == 0 || size.h == 0 || pitch < row {
        return None;
    }
    let mut rgba = Vec::with_capacity(row * size.h as usize);
    for line in bgra.chunks(pitch).take(size.h as usize) {
        for pixel in line.get(..row)?.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    if rgba.len() != row * size.h as usize {
        return None;
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size.w, size.h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&rgba).ok()?;
    writer.finish().ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(png: &[u8]) -> (u32, u32, Vec<u8>) {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        pixels.truncate(info.buffer_size());
        (info.width, info.height, pixels)
    }

    #[test]
    fn padded_bgra_rows_become_a_tight_rgba_png() {
        let pitch = 256;
        let mut bgra = vec![0xee; pitch * 2];
        bgra[..8].copy_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255]);
        bgra[pitch..pitch + 8].copy_from_slice(&[7, 8, 9, 255, 10, 11, 12, 255]);
        let png = png_from_bgra(Size::new(2, 2), pitch, &bgra).unwrap();
        assert_eq!(
            decoded(&png),
            (
                2,
                2,
                vec![3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]
            )
        );
    }

    #[test]
    fn copy_rows_are_padded_to_the_direct3d_pitch_alignment() {
        let cases = [(1, 256), (64, 256), (65, 512), (1920, 7680), (270, 1280)];
        for (width, expected) in cases {
            assert_eq!(row_pitch(width), expected, "{width}");
        }
    }

    #[test]
    fn missing_rows_or_an_empty_image_give_no_png() {
        assert_eq!(png_from_bgra(Size::new(2, 2), 8, &[0; 8]), None);
        assert_eq!(png_from_bgra(Size::new(0, 0), 0, &[]), None);
    }
}
