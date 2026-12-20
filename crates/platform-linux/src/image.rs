pub(crate) fn png_from_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(png: &[u8]) -> (u32, u32, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        pixels.truncate(info.buffer_size());
        (info.width, info.height, pixels)
    }

    #[test]
    fn rgba_pixels_survive_a_png_round_trip() {
        let rgba: Vec<u8> = (0..24).collect();
        let png = png_from_rgba(3, 2, &rgba).unwrap();
        assert_eq!(decoded(&png), (3, 2, rgba));
    }

    #[test]
    fn a_png_is_not_made_from_too_few_pixels() {
        assert_eq!(png_from_rgba(2, 2, &[0; 4]), None);
    }
}
