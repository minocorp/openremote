use crate::types::Chroma;

pub const fn chroma_format_idc(chroma: Chroma) -> u32 {
    match chroma {
        Chroma::Yuv420 => 1,
        Chroma::Yuv422 => 2,
        Chroma::Yuv444 => 3,
    }
}

pub(crate) const fn chroma_of_format_idc(idc: u32) -> Option<Chroma> {
    match idc {
        1 => Some(Chroma::Yuv420),
        2 => Some(Chroma::Yuv422),
        3 => Some(Chroma::Yuv444),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_subsampling_has_its_own_chroma_format_idc_and_maps_back() {
        for (chroma, idc) in [(Chroma::Yuv420, 1), (Chroma::Yuv422, 2), (Chroma::Yuv444, 3)] {
            assert_eq!(chroma_format_idc(chroma), idc);
            assert_eq!(chroma_of_format_idc(idc), Some(chroma));
        }
    }

    #[test]
    fn monochrome_and_unknown_chroma_format_idcs_have_no_subsampling() {
        assert_eq!(chroma_of_format_idc(0), None);
        assert_eq!(chroma_of_format_idc(4), None);
    }
}
