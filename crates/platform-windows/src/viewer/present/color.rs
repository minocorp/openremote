use openremote_media::ColorSpace;

const KR: f32 = 0.2126;
const KB: f32 = 0.0722;
const KG: f32 = 1.0 - KR - KB;
const DISPLAY_P3_TO_SRGB: [[f32; 3]; 3] = [
    [1.224_94, -0.224_94, 0.0],
    [-0.042_057, 1.042_057, 0.0],
    [-0.019_637_6, -0.078_636, 1.098_274],
];

pub(crate) type Rows = [[f32; 4]; 3];

pub(crate) fn rows(color: ColorSpace) -> Rows {
    let video = bt709_limited_to_rgb();
    match color {
        ColorSpace::Srgb => video,
        ColorSpace::DisplayP3 => DISPLAY_P3_TO_SRGB.map(|gamut| folded(gamut, &video)),
    }
}

fn folded(gamut: [f32; 3], video: &Rows) -> [f32; 4] {
    std::array::from_fn(|column| {
        gamut
            .iter()
            .zip(video)
            .map(|(weight, row)| weight * row[column])
            .sum()
    })
}

fn bt709_limited_to_rgb() -> Rows {
    let luma_gain = 255.0 / 219.0;
    let luma_offset = -16.0 / 219.0;
    let chroma_gain = 255.0 / 224.0;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(color: ColorSpace, y: u8, cb: u8, cr: u8) -> [f32; 3] {
        let sample = [y, cb, cr].map(|value| f32::from(value) / 255.0);
        rows(color).map(|row| row[0] * sample[0] + row[1] * sample[1] + row[2] * sample[2] + row[3])
    }

    fn close(actual: [f32; 3], expected: [f32; 3]) -> bool {
        actual.iter().zip(expected).all(|(a, e)| (a - e).abs() < 0.01)
    }

    #[test]
    fn srgb_video_range_samples_reach_full_range_colours() {
        let cases = [
            ((16, 128, 128), [0.0, 0.0, 0.0]),
            ((235, 128, 128), [1.0, 1.0, 1.0]),
            ((63, 102, 240), [1.0, 0.0, 0.0]),
            ((173, 42, 26), [0.0, 1.0, 0.0]),
            ((32, 240, 118), [0.0, 0.0, 1.0]),
        ];
        for ((y, cb, cr), expected) in cases {
            let rgb = shown(ColorSpace::Srgb, y, cb, cr);
            assert!(close(rgb, expected), "{y} {cb} {cr} -> {rgb:?}");
        }
    }

    #[test]
    fn display_p3_keeps_greys_neutral() {
        for (y, level) in [(16, 0.0), (126, 0.5), (235, 1.0)] {
            let rgb = shown(ColorSpace::DisplayP3, y, 128, 128);
            assert!(close(rgb, [level; 3]), "{y} -> {rgb:?}");
        }
    }

    #[test]
    fn display_p3_primaries_land_outside_the_srgb_primaries() {
        let cases = [
            ((63, 102, 240), [1.2249, -0.0421, -0.0196]),
            ((173, 42, 26), [-0.2249, 1.0421, -0.0786]),
            ((32, 240, 118), [0.0, 0.0, 1.0983]),
        ];
        for ((y, cb, cr), expected) in cases {
            let rgb = shown(ColorSpace::DisplayP3, y, cb, cr);
            assert!(close(rgb, expected), "{y} {cb} {cr} -> {rgb:?}");
        }
    }
}
