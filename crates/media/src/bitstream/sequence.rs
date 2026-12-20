use super::{annexb::push_nal, writer::BitWriter, writer::with_emulation_prevention};
use crate::types::{Chroma, ColorSpace, Size};

const SQUARE_PIXELS: u32 = 1;
const UNSPECIFIED_VIDEO_FORMAT: u32 = 5;
const PRIMARIES_BT709: u32 = 1;
const PRIMARIES_P3_D65: u32 = 12;
const TRANSFER_IEC_61966_2_1: u32 = 13;
const MATRIX_BT709: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sequence {
    pub size: Size,
    pub chroma: Chroma,
    pub level_idc: u8,
    pub references: u8,
    pub color: ColorSpace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crop {
    pub right: u32,
    pub bottom: u32,
}

pub(crate) fn push_parameter_set(stream: &mut Vec<u8>, header: &[u8], rbsp: &[u8]) {
    let mut nal = header.to_vec();
    nal.extend_from_slice(&with_emulation_prevention(rbsp));
    push_nal(stream, &nal);
}

pub fn crop(chroma: Chroma, size: Size, coded: Size) -> Option<Crop> {
    let (unit_w, unit_h) = chroma_units(chroma);
    let crop = Crop {
        right: coded.w.saturating_sub(size.w) / unit_w,
        bottom: coded.h.saturating_sub(size.h) / unit_h,
    };
    (crop.right > 0 || crop.bottom > 0).then_some(crop)
}

pub(crate) fn write_crop(bits: &mut BitWriter, crop: Option<Crop>) {
    bits.flag(crop.is_some());
    if let Some(crop) = crop {
        bits.ue(0);
        bits.ue(crop.right);
        bits.ue(0);
        bits.ue(crop.bottom);
    }
}

pub(crate) fn write_vui_signal(bits: &mut BitWriter, sequence: &Sequence) {
    bits.flag(true);
    bits.bits(SQUARE_PIXELS, 8);
    bits.flag(false);
    bits.flag(true);
    bits.bits(UNSPECIFIED_VIDEO_FORMAT, 3);
    bits.flag(false);
    bits.flag(true);
    bits.bits(colour_primaries(sequence.color), 8);
    bits.bits(TRANSFER_IEC_61966_2_1, 8);
    bits.bits(MATRIX_BT709, 8);
    bits.flag(false);
}

const fn colour_primaries(color: ColorSpace) -> u32 {
    match color {
        ColorSpace::Srgb => PRIMARIES_BT709,
        ColorSpace::DisplayP3 => PRIMARIES_P3_D65,
    }
}

const fn chroma_units(chroma: Chroma) -> (u32, u32) {
    match chroma {
        Chroma::Yuv420 => (2, 2),
        Chroma::Yuv422 => (2, 1),
        Chroma::Yuv444 => (1, 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitstream::reader::BitReader;

    #[test]
    fn coded_padding_is_cropped_back_in_chroma_units() {
        let cases = [
            (
                Chroma::Yuv420,
                Size::new(1920, 1080),
                Size::new(1920, 1088),
                Some((0, 4)),
            ),
            (
                Chroma::Yuv444,
                Size::new(1920, 1080),
                Size::new(1920, 1088),
                Some((0, 8)),
            ),
            (
                Chroma::Yuv420,
                Size::new(2560, 1440),
                Size::new(2560, 1472),
                Some((0, 16)),
            ),
            (
                Chroma::Yuv420,
                Size::new(1366, 768),
                Size::new(1368, 768),
                Some((1, 0)),
            ),
            (
                Chroma::Yuv420,
                Size::new(1366, 768),
                Size::new(1376, 768),
                Some((5, 0)),
            ),
            (
                Chroma::Yuv420,
                Size::new(1366, 768),
                Size::new(1408, 768),
                Some((21, 0)),
            ),
            (
                Chroma::Yuv444,
                Size::new(1366, 768),
                Size::new(1376, 768),
                Some((10, 0)),
            ),
            (
                Chroma::Yuv422,
                Size::new(1366, 762),
                Size::new(1376, 768),
                Some((5, 6)),
            ),
            (Chroma::Yuv444, Size::new(3840, 2160), Size::new(3840, 2160), None),
            (Chroma::Yuv420, Size::new(1280, 720), Size::new(1280, 720), None),
            (Chroma::Yuv420, Size::new(1920, 1080), Size::new(1280, 720), None),
        ];
        for (chroma, size, coded, expected) in cases {
            let expected = expected.map(|(right, bottom)| Crop { right, bottom });
            assert_eq!(
                crop(chroma, size, coded),
                expected,
                "{chroma:?} {size:?} {coded:?}"
            );
        }
    }

    #[test]
    fn a_crop_window_is_written_as_four_offsets_after_its_flag() {
        let mut bits = BitWriter::default();
        write_crop(&mut bits, Some(Crop { right: 5, bottom: 4 }));
        write_crop(&mut bits, None);
        let rbsp = bits.into_rbsp();
        let mut reader = BitReader::new(&rbsp);
        assert_eq!(reader.flag(), Some(true));
        let offsets: Vec<u32> = (0..4).map(|_| reader.ue().unwrap()).collect();
        assert_eq!(offsets, [0, 5, 0, 4]);
        assert_eq!(reader.flag(), Some(false));
    }

    #[test]
    fn pixels_are_square_colour_primaries_follow_the_colour_space_and_the_rest_of_the_signal_is_fixed() {
        for (color, primaries) in [(ColorSpace::Srgb, 1), (ColorSpace::DisplayP3, 12)] {
            let sequence = Sequence {
                size: Size::new(1920, 1080),
                chroma: Chroma::Yuv420,
                level_idc: 0,
                references: 1,
                color,
            };
            let mut bits = BitWriter::default();
            write_vui_signal(&mut bits, &sequence);
            let rbsp = bits.into_rbsp();
            let mut reader = BitReader::new(&rbsp);
            assert_eq!((reader.flag(), reader.bits(8)), (Some(true), Some(1)));
            assert_eq!(reader.flag(), Some(false));
            assert_eq!(reader.flag(), Some(true));
            assert_eq!(reader.bits(3), Some(5));
            assert_eq!(reader.flag(), Some(false));
            assert_eq!(reader.flag(), Some(true));
            assert_eq!(
                (reader.bits(8), reader.bits(8), reader.bits(8)),
                (Some(primaries), Some(13), Some(1)),
                "{color:?}"
            );
            assert_eq!(reader.flag(), Some(false));
        }
    }

    #[test]
    fn a_parameter_set_is_a_start_code_its_header_and_its_escaped_payload() {
        let mut stream = Vec::new();
        push_parameter_set(&mut stream, &[0x42, 0x01], &[0, 0, 1, 7]);
        assert_eq!(stream, [0, 0, 0, 1, 0x42, 0x01, 0, 0, 3, 1, 7]);
    }
}
