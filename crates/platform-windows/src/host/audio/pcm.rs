pub(crate) const SAMPLE_RATE: u32 = 48_000;
pub(crate) const CHANNELS: u16 = 2;
pub(crate) const BYTES_PER_SAMPLE: u16 = 4;
pub(crate) const FRAME_BYTES: u16 = CHANNELS * BYTES_PER_SAMPLE;

pub(crate) fn decode_into(bytes: &[u8], samples: &mut Vec<f32>) {
    samples.clear();
    samples.extend(
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&sample| f32::from_le_bytes(sample)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_endian_floats_replace_what_was_decoded_before() {
        let bytes: Vec<u8> = [0.5_f32, -1.0, 0.25]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let mut samples = vec![9.0; 7];
        decode_into(&bytes, &mut samples);
        assert_eq!(samples, [0.5, -1.0, 0.25]);
    }

    #[test]
    fn a_frame_is_two_four_byte_samples() {
        assert_eq!(FRAME_BYTES, 8);
        assert_eq!(SAMPLE_RATE / 100, 480);
    }
}
