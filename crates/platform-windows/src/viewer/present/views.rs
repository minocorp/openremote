const ALWAYS_SET: u32 = 1 << 12;

pub(crate) const AYUV_LUMA: [u32; 4] = [2, 1, 0, 3];
pub(crate) const AYUV_CHROMA: [u32; 4] = [1, 0, 2, 3];

pub(crate) const fn component_mapping(sources: [u32; 4]) -> u32 {
    (sources[0] & 7) | (sources[1] & 7) << 3 | (sources[2] & 7) << 6 | (sources[3] & 7) << 9 | ALWAYS_SET
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewed(mapping: u32, texel: [u8; 4]) -> [u8; 4] {
        std::array::from_fn(|component| texel[(mapping >> (3 * component) & 7) as usize])
    }

    #[test]
    fn the_identity_mapping_is_the_direct3d_default() {
        assert_eq!(component_mapping([0, 1, 2, 3]), 0x1688);
    }

    #[test]
    fn ayuv_views_put_luma_in_red_and_blue_then_red_difference_in_red_and_green() {
        let (y, cb, cr, alpha) = (200, 90, 160, 255);
        let texel = [cr, cb, y, alpha];
        assert_eq!(viewed(component_mapping(AYUV_LUMA), texel)[0], y);
        assert_eq!(viewed(component_mapping(AYUV_CHROMA), texel)[..2], [cb, cr]);
    }
}
