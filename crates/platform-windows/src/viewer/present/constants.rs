use openremote_media::ColorSpace;

use crate::viewer::present::color;

pub(crate) fn constants(color: ColorSpace, footprint: [f32; 2]) -> [f32; 16] {
    let mut values = [0.0; 16];
    for (slot, value) in values
        .iter_mut()
        .zip(color::rows(color).iter().flatten().chain(&footprint))
    {
        *slot = *value;
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colour_rows_come_first_and_the_footprint_last() {
        let values = constants(ColorSpace::Srgb, [0.25, 0.5]);
        let rows: Vec<f32> = color::rows(ColorSpace::Srgb).iter().flatten().copied().collect();
        assert_eq!(values[..12].to_vec(), rows);
        assert_eq!(values[12..], [0.25, 0.5, 0.0, 0.0]);
    }
}
