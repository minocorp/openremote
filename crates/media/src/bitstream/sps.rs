use super::{
    annexb::{NalKind, nal_units},
    chroma::chroma_of_format_idc,
    reader::BitReader,
};
use crate::types::{Chroma, Codec};

const H264_PROFILES_WITH_CHROMA_FORMAT: [u32; 13] =
    [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];
const PROFILE_TIER_LEVEL_GENERAL_BITS: usize = 2 + 1 + 5 + 32 + 4 + 43 + 1 + 8;
const SUB_LAYER_PROFILE_BITS: usize = 88;
const SUB_LAYER_LEVEL_BITS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpsFormat {
    pub chroma: Chroma,
    pub bit_depth: u8,
}

impl SpsFormat {
    pub fn parse(codec: Codec, nal: &[u8]) -> Option<Self> {
        if nal.len() < 2 || NalKind::of(codec, nal) != NalKind::Sps {
            return None;
        }
        match codec {
            Codec::Hevc => hevc(&nal[2..]),
            Codec::H264 => h264(&nal[1..]),
        }
    }

    pub fn find_in_annexb(codec: Codec, stream: &[u8]) -> Option<Self> {
        nal_units(stream)
            .find(|nal| NalKind::of(codec, nal) == NalKind::Sps)
            .and_then(|nal| Self::parse(codec, nal))
    }

    pub const fn writable(self) -> bool {
        self.bit_depth == 8 && !matches!(self.chroma, Chroma::Yuv422)
    }

    fn from_fields(chroma_format_idc: u32, bit_depth_minus8: u32) -> Option<Self> {
        Some(Self {
            chroma: chroma_of_format_idc(chroma_format_idc)?,
            bit_depth: u8::try_from(bit_depth_minus8.checked_add(8)?).ok()?,
        })
    }
}

pub fn skip_profile_tier_level(bits: &mut BitReader, max_sub_layers_minus1: u32) -> Option<()> {
    bits.skip(PROFILE_TIER_LEVEL_GENERAL_BITS)?;
    let mut present = Vec::new();
    for _ in 0..max_sub_layers_minus1 {
        present.push((bits.flag()?, bits.flag()?));
    }
    if max_sub_layers_minus1 > 0 {
        bits.skip(2 * (8 - max_sub_layers_minus1 as usize))?;
    }
    for (profile, level) in present {
        if profile {
            bits.skip(SUB_LAYER_PROFILE_BITS)?;
        }
        if level {
            bits.skip(SUB_LAYER_LEVEL_BITS)?;
        }
    }
    Some(())
}

fn hevc(payload: &[u8]) -> Option<SpsFormat> {
    let mut bits = BitReader::new(payload);
    bits.skip(4)?;
    let max_sub_layers_minus1 = bits.bits(3)?;
    bits.skip(1)?;
    skip_profile_tier_level(&mut bits, max_sub_layers_minus1)?;
    bits.ue()?;
    let chroma_format_idc = bits.ue()?;
    if chroma_format_idc == 3 {
        bits.skip(1)?;
    }
    bits.ue()?;
    bits.ue()?;
    if bits.flag()? {
        for _ in 0..4 {
            bits.ue()?;
        }
    }
    let bit_depth_luma_minus8 = bits.ue()?;
    SpsFormat::from_fields(chroma_format_idc, bit_depth_luma_minus8)
}

fn h264(payload: &[u8]) -> Option<SpsFormat> {
    let mut bits = BitReader::new(payload);
    let profile_idc = bits.bits(8)?;
    bits.skip(16)?;
    bits.ue()?;
    if !H264_PROFILES_WITH_CHROMA_FORMAT.contains(&profile_idc) {
        return SpsFormat::from_fields(1, 0);
    }
    let chroma_format_idc = bits.ue()?;
    if chroma_format_idc == 3 {
        bits.skip(1)?;
    }
    let bit_depth_luma_minus8 = bits.ue()?;
    SpsFormat::from_fields(chroma_format_idc, bit_depth_luma_minus8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitstream::{
        H264Coding, HevcCoding, HevcLayout, HevcTools, Sequence, h264_parameter_sets, hevc_parameter_sets,
        keyframes::{Keyframe, RECORDED},
        writer::BitWriter,
    };
    use crate::types::{ColorSpace, Size};

    const YUV420_8: SpsFormat = SpsFormat {
        chroma: Chroma::Yuv420,
        bit_depth: 8,
    };

    fn recorded_sps(keyframe: &Keyframe) -> &'static [u8] {
        nal_units(keyframe.annexb)
            .find(|nal| NalKind::of(keyframe.codec, nal) == NalKind::Sps)
            .unwrap()
    }

    #[test]
    fn reads_chroma_and_depth_from_keyframes_recorded_from_a_hardware_encoder() {
        for Keyframe {
            codec,
            chroma,
            bit_depth,
            annexb,
        } in RECORDED
        {
            assert_eq!(
                SpsFormat::find_in_annexb(codec, annexb),
                Some(SpsFormat { chroma, bit_depth }),
                "{codec:?} {chroma:?} {bit_depth}"
            );
        }
    }

    #[test]
    fn table_of_hand_built_h264_parameter_sets() {
        let cases: [(&[u8], Option<SpsFormat>); 6] = [
            (&[0x67, 0x42, 0xc0, 0x1f, 0x8c], Some(YUV420_8)),
            (&[0x67, 0x64, 0x00, 0x1f, 0xac, 0x80], Some(YUV420_8)),
            (
                &[0x67, 0xf4, 0x00, 0x1f, 0x91],
                Some(SpsFormat {
                    chroma: Chroma::Yuv444,
                    bit_depth: 8,
                }),
            ),
            (
                &[0x67, 0x7a, 0x00, 0x1f, 0xb6],
                Some(SpsFormat {
                    chroma: Chroma::Yuv422,
                    bit_depth: 10,
                }),
            ),
            (&[0x67, 0x64, 0x00, 0x1f, 0xe0], None),
            (&[0x68, 0xce, 0x3c, 0x80], None),
        ];
        for (nal, expected) in cases {
            assert_eq!(SpsFormat::parse(Codec::H264, nal), expected, "{nal:02x?}");
        }
    }

    fn written(codec: Codec, chroma: Chroma) -> Vec<u8> {
        let sequence = Sequence {
            size: Size::new(1920, 1080),
            chroma,
            level_idc: 120,
            references: 1,
            color: ColorSpace::Srgb,
        };
        match codec {
            Codec::H264 => h264_parameter_sets(
                &sequence,
                &H264Coding {
                    coded: Size::new(1920, 1080),
                    cabac: true,
                    transform_8x8: true,
                    log2_max_frame_num: 16,
                },
            ),
            Codec::Hevc => hevc_parameter_sets(
                &sequence,
                &HevcCoding {
                    coded: Size::new(1920, 1088),
                    high_tier: false,
                    layout: HevcLayout {
                        min_cu_log2: 3,
                        max_cu_log2: 5,
                        min_tu_log2: 2,
                        max_tu_log2: 5,
                        depth_inter: 3,
                        depth_intra: 3,
                    },
                    tools: HevcTools::SAO,
                    log2_max_poc_lsb: 16,
                },
            ),
        }
    }

    #[test]
    fn only_eight_bit_four_two_zero_and_four_four_four_are_writable_and_those_come_back_out_of_the_writer() {
        for codec in [Codec::H264, Codec::Hevc] {
            for chroma in [Chroma::Yuv420, Chroma::Yuv422, Chroma::Yuv444] {
                for bit_depth in [8, 10, 12] {
                    let format = SpsFormat { chroma, bit_depth };
                    let writable = bit_depth == 8 && chroma != Chroma::Yuv422;
                    assert_eq!(format.writable(), writable, "{format:?}");
                    if writable {
                        assert_eq!(
                            SpsFormat::find_in_annexb(codec, &written(codec, chroma)),
                            Some(format),
                            "{codec:?} {format:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn streams_without_a_sequence_parameter_set_have_no_format() {
        let cases: [(Codec, &[u8]); 3] = [
            (Codec::H264, &[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]),
            (Codec::Hevc, &[0, 0, 0, 1, 0x26, 0x01, 0xaf]),
            (Codec::Hevc, &[]),
        ];
        for (codec, stream) in cases {
            assert_eq!(
                SpsFormat::find_in_annexb(codec, stream),
                None,
                "{codec:?} {stream:02x?}"
            );
        }
    }

    #[test]
    fn truncated_parameter_sets_are_rejected() {
        for keyframe in RECORDED {
            let sps = recorded_sps(&keyframe);
            assert_eq!(
                SpsFormat::parse(keyframe.codec, &sps[..4]),
                None,
                "{:?}",
                keyframe.codec
            );
        }
        assert_eq!(SpsFormat::parse(Codec::Hevc, &[0x42, 0x01, 0x01, 0x01]), None);
        assert_eq!(SpsFormat::parse(Codec::H264, &[0x67]), None);
    }

    #[test]
    fn other_nal_units_are_not_parameter_sets() {
        for keyframe in RECORDED {
            for nal in
                nal_units(keyframe.annexb).filter(|nal| NalKind::of(keyframe.codec, nal) != NalKind::Sps)
            {
                assert_eq!(SpsFormat::parse(keyframe.codec, nal), None);
            }
        }
    }

    #[test]
    fn sub_layer_profiles_and_levels_are_skipped_only_when_present() {
        let cases = [
            (0, vec![], 96),
            (2, vec![(true, false), (false, true)], 96 + 4 + 12 + 88 + 8),
            (1, vec![(true, true)], 96 + 2 + 14 + 88 + 8),
            (7, vec![(false, false); 7], 96 + 14 + 2),
        ];
        for (max_sub_layers_minus1, present, length) in cases {
            let mut writer = BitWriter::default();
            writer.bits(0, 96);
            for &(profile, level) in &present {
                writer.flag(profile);
                writer.flag(level);
            }
            writer.bits(0, length - 96 - 2 * u32::try_from(present.len()).unwrap());
            writer.bits(0b1011, 4);
            let rbsp = writer.into_rbsp();
            let mut bits = BitReader::new(&rbsp);
            assert_eq!(
                skip_profile_tier_level(&mut bits, max_sub_layers_minus1),
                Some(())
            );
            assert_eq!(
                bits.position(),
                length as usize,
                "{max_sub_layers_minus1} {present:?}"
            );
            assert_eq!(bits.bits(4), Some(0b1011));
        }
    }

    #[test]
    fn a_profile_tier_level_cut_short_is_refused() {
        let mut bits = BitReader::new(&[0; 12]);
        assert_eq!(skip_profile_tier_level(&mut bits, 0), Some(()));
        let mut bits = BitReader::new(&[0; 11]);
        assert_eq!(skip_profile_tier_level(&mut bits, 0), None);
        let mut bits = BitReader::new(&[0; 12]);
        assert_eq!(skip_profile_tier_level(&mut bits, 1), None);
    }
}
