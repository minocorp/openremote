use openremote_media::{Rect, Size};

const KR: f32 = 0.2126;
const KB: f32 = 0.0722;
const KG: f32 = 1.0 - KR - KB;

pub(crate) type Rows = [[f32; 4]; 3];

pub(crate) fn bt709_limited_to_rgb(bit_depth: u8) -> Rows {
    let step = f32::from(1u16 << (bit_depth.clamp(8, 16) - 8));
    let container = if bit_depth <= 8 {
        255.0
    } else {
        65535.0 / f32::from(1u16 << (16 - bit_depth.min(16)))
    };
    let luma_gain = container / (219.0 * step);
    let luma_offset = -16.0 / 219.0;
    let chroma_gain = container / (224.0 * step);
    let chroma_offset = -128.0 / 224.0;
    let red_from_cr = 2.0 * (1.0 - KR);
    let blue_from_cb = 2.0 * (1.0 - KB);
    let green_from_blue_difference = 2.0 * KB * (1.0 - KB) / KG;
    let green_from_red_difference = 2.0 * KR * (1.0 - KR) / KG;
    [
        [
            luma_gain,
            0.0,
            red_from_cr * chroma_gain,
            luma_offset + red_from_cr * chroma_offset,
        ],
        [
            luma_gain,
            -green_from_blue_difference * chroma_gain,
            -green_from_red_difference * chroma_gain,
            luma_offset - (green_from_blue_difference + green_from_red_difference) * chroma_offset,
        ],
        [
            luma_gain,
            blue_from_cb * chroma_gain,
            0.0,
            luma_offset + blue_from_cb * chroma_offset,
        ],
    ]
}

pub(crate) fn uniforms(bit_depth: u8, video: Size, viewport: Rect) -> [u8; 64] {
    let rows = bt709_limited_to_rgb(bit_depth);
    let footprint = if Size::new(viewport.w, viewport.h) == video {
        [0.0; 4]
    } else {
        [reciprocal(viewport.w), reciprocal(viewport.h), 0.0, 0.0]
    };
    let mut bytes = [0u8; 64];
    for (chunk, value) in bytes
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(rows.iter().flatten().chain(footprint.iter()))
    {
        chunk.copy_from_slice(&value.to_ne_bytes());
    }
    bytes
}

fn reciprocal(extent: u32) -> f32 {
    1.0 / f32::from(u16::try_from(extent.max(1)).unwrap_or(u16::MAX))
}

#[cfg(test)]
pub(crate) fn apply(rows: &Rows, sample: [f32; 3]) -> [f32; 3] {
    rows.map(|row| row[0] * sample[0] + row[1] * sample[1] + row[2] * sample[2] + row[3])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eight_bit(y: u8, cb: u8, cr: u8) -> [f32; 3] {
        [y, cb, cr].map(|value| f32::from(value) / 255.0)
    }

    fn ten_bit_in_sixteen(y: u16, cb: u16, cr: u16) -> [f32; 3] {
        [y, cb, cr].map(|value| f32::from(value << 6) / 65535.0)
    }

    fn close(actual: [f32; 3], expected: [f32; 3]) -> bool {
        actual.iter().zip(expected).all(|(a, e)| (a - e).abs() < 0.01)
    }

    fn floats(bytes: &[u8; 64]) -> Vec<f32> {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_ne_bytes(*chunk))
            .collect()
    }

    #[test]
    fn eight_bit_video_range_reaches_the_primary_colours() {
        let rows = bt709_limited_to_rgb(8);
        let cases = [
            ((16, 128, 128), [0.0, 0.0, 0.0]),
            ((235, 128, 128), [1.0, 1.0, 1.0]),
            ((63, 102, 240), [1.0, 0.0, 0.0]),
            ((173, 42, 26), [0.0, 1.0, 0.0]),
            ((32, 240, 118), [0.0, 0.0, 1.0]),
        ];
        for ((y, cb, cr), expected) in cases {
            let rgb = apply(&rows, eight_bit(y, cb, cr));
            assert!(close(rgb, expected), "{y} {cb} {cr} -> {rgb:?}");
        }
    }

    #[test]
    fn ten_bit_samples_stored_in_the_high_bits_reach_the_same_colours() {
        let rows = bt709_limited_to_rgb(10);
        let cases = [
            ((64, 512, 512), [0.0, 0.0, 0.0]),
            ((940, 512, 512), [1.0, 1.0, 1.0]),
            ((250, 409, 960), [1.0, 0.0, 0.0]),
        ];
        for ((y, cb, cr), expected) in cases {
            let rgb = apply(&rows, ten_bit_in_sixteen(y, cb, cr));
            assert!(close(rgb, expected), "{y} {cb} {cr} -> {rgb:?}");
        }
    }

    #[test]
    fn one_to_one_drawing_samples_without_a_footprint() {
        let values = floats(&uniforms(8, Size::new(1920, 1080), Rect::new(0, 0, 1920, 1080)));
        assert_eq!(&values[12..], &[0.0; 4]);
        assert_eq!(values[..4].to_vec(), bt709_limited_to_rgb(8)[0].to_vec());
    }

    #[test]
    fn scaled_drawing_samples_one_output_pixel_footprint() {
        let values = floats(&uniforms(10, Size::new(3840, 2160), Rect::new(0, 0, 1920, 1080)));
        assert_eq!(&values[12..14], &[1.0 / 1920.0, 1.0 / 1080.0]);
        assert_eq!(values[..4].to_vec(), bt709_limited_to_rgb(10)[0].to_vec());
    }
}
