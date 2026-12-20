use super::*;
use crate::{
    bitstream::{
        annexb::{NalKind, nal_units},
        keyframes::RECORDED,
        reader::BitReader,
        sps::{SpsFormat, skip_profile_tier_level},
    },
    types::{Codec, ColorSpace},
};

const LAYOUT: HevcLayout = HevcLayout {
    min_cu_log2: 3,
    max_cu_log2: 5,
    min_tu_log2: 2,
    max_tu_log2: 5,
    depth_inter: 3,
    depth_intra: 3,
};

fn sequence(chroma: Chroma, color: ColorSpace) -> Sequence {
    Sequence {
        size: Size::new(1920, 1080),
        chroma,
        level_idc: 153,
        references: 3,
        color,
    }
}

fn coding(tools: HevcTools) -> HevcCoding {
    HevcCoding {
        coded: Size::new(1920, 1088),
        high_tier: false,
        layout: LAYOUT,
        tools,
        log2_max_poc_lsb: 16,
    }
}

fn payload(stream: &[u8], wanted: NalKind) -> BitReader {
    let nal = nal_units(stream)
        .find(|nal| NalKind::of(Codec::Hevc, nal) == wanted)
        .unwrap();
    BitReader::new(&nal[2..])
}

fn profile_tier_level_bytes(stream: &[u8]) -> Vec<u8> {
    let mut bits = payload(stream, NalKind::Sps);
    bits.skip(8).unwrap();
    (0..12)
        .map(|_| u8::try_from(bits.bits(8).unwrap()).unwrap())
        .collect()
}

fn ue_list(bits: &mut BitReader, count: usize) -> Vec<u32> {
    (0..count).map(|_| bits.ue().unwrap()).collect()
}

fn flags(bits: &mut BitReader, count: usize) -> Vec<bool> {
    (0..count).map(|_| bits.flag().unwrap()).collect()
}

fn video_signal(bits: &mut BitReader) -> (u32, bool, u32, u32, u32) {
    assert!(bits.flag().unwrap());
    let format = bits.bits(3).unwrap();
    let full_range = bits.flag().unwrap();
    assert!(bits.flag().unwrap());
    (
        format,
        full_range,
        bits.bits(8).unwrap(),
        bits.bits(8).unwrap(),
        bits.bits(8).unwrap(),
    )
}

fn square_pixels(bits: &mut BitReader) {
    assert_eq!((bits.flag(), bits.bits(8)), (Some(true), Some(1)));
    assert_eq!(bits.flag(), Some(false));
}

fn skip_to_vui(bits: &mut BitReader) {
    bits.skip(8).unwrap();
    skip_profile_tier_level(bits, 0).unwrap();
    ue_list(bits, 4);
    assert_eq!(bits.flag(), Some(true));
    ue_list(bits, 4 + 3);
    bits.skip(1).unwrap();
    ue_list(bits, 3 + 6);
    bits.skip(4).unwrap();
    bits.ue().unwrap();
    bits.skip(4).unwrap();
}

#[test]
fn parameter_sets_carry_the_requested_chroma_at_eight_bits() {
    for chroma in [Chroma::Yuv420, Chroma::Yuv444] {
        for tools in [HevcTools::SAO, HevcTools::TRANSFORM_SKIP | HevcTools::CU_QP_DELTA] {
            let stream = hevc_parameter_sets(&sequence(chroma, ColorSpace::Srgb), &coding(tools));
            assert_eq!(
                SpsFormat::find_in_annexb(Codec::Hevc, &stream),
                Some(SpsFormat { chroma, bit_depth: 8 }),
                "{chroma:?} {tools:?}"
            );
        }
    }
}

#[test]
fn video_sequence_and_picture_parameter_sets_are_separate_nal_units_in_decoding_order() {
    let stream = hevc_parameter_sets(
        &sequence(Chroma::Yuv444, ColorSpace::Srgb),
        &coding(HevcTools::SAO),
    );
    let kinds: Vec<NalKind> = nal_units(&stream)
        .map(|nal| NalKind::of(Codec::Hevc, nal))
        .collect();
    assert_eq!(kinds, [NalKind::Vps, NalKind::Sps, NalKind::Pps]);
    let headers: Vec<&[u8]> = nal_units(&stream).map(|nal| &nal[..2]).collect();
    assert_eq!(headers, [[0x40, 0x01], [0x42, 0x01], [0x44, 0x01]]);
}

#[test]
fn profiles_match_keyframes_recorded_from_a_hardware_encoder() {
    for chroma in [Chroma::Yuv420, Chroma::Yuv444] {
        let recorded = RECORDED
            .iter()
            .find(|keyframe| {
                keyframe.codec == Codec::Hevc && keyframe.chroma == chroma && keyframe.bit_depth == 8
            })
            .unwrap();
        let ours = hevc_parameter_sets(&sequence(chroma, ColorSpace::Srgb), &coding(HevcTools::SAO));
        let expected = profile_tier_level_bytes(recorded.annexb);
        let actual = profile_tier_level_bytes(&ours);
        assert_eq!(actual[..11], expected[..11], "{chroma:?}");
        assert_eq!(actual[11], 153);
    }
}

#[test]
fn the_profile_tier_level_follows_chroma_and_tier_for_a_progressive_unpacked_frame_only_source() {
    let cases = [
        (Chroma::Yuv420, false, 1, 0x6000_0000),
        (Chroma::Yuv420, true, 1, 0x6000_0000),
        (Chroma::Yuv422, false, 4, 0x0800_0000),
        (Chroma::Yuv444, true, 4, 0x0800_0000),
    ];
    for (chroma, high_tier, profile_idc, compatibility) in cases {
        let stream = hevc_parameter_sets(
            &sequence(chroma, ColorSpace::Srgb),
            &HevcCoding {
                high_tier,
                ..coding(HevcTools::SAO)
            },
        );
        let mut bits = payload(&stream, NalKind::Sps);
        bits.skip(8).unwrap();
        assert_eq!(bits.bits(2), Some(0));
        assert_eq!(bits.flag(), Some(high_tier));
        assert_eq!(bits.bits(5), Some(profile_idc));
        assert_eq!(bits.bits(32), Some(compatibility));
        assert_eq!(flags(&mut bits, 4), [true, false, true, true]);
        let constraints = if profile_idc == 4 { 0b1_1100_0001 } else { 0 };
        assert_eq!(bits.bits(9), Some(constraints), "{chroma:?}");
        assert_eq!(bits.bits(32), Some(0));
        assert_eq!(bits.bits(2), Some(0));
        assert_eq!(bits.flag(), Some(false));
        assert_eq!(bits.bits(8), Some(153));
    }
}

#[test]
fn the_video_parameter_set_reads_back_field_by_field() {
    let stream = hevc_parameter_sets(
        &sequence(Chroma::Yuv420, ColorSpace::Srgb),
        &coding(HevcTools::SAO),
    );
    let mut bits = payload(&stream, NalKind::Vps);
    assert_eq!(bits.bits(4), Some(0));
    assert_eq!(flags(&mut bits, 2), [true, true]);
    assert_eq!(bits.bits(6), Some(0));
    assert_eq!(bits.bits(3), Some(0));
    assert_eq!(bits.flag(), Some(true));
    assert_eq!(bits.bits(16), Some(0xffff));
    skip_profile_tier_level(&mut bits, 0).unwrap();
    assert_eq!(bits.flag(), Some(false));
    assert_eq!(ue_list(&mut bits, 3), [3, 0, 0]);
    assert_eq!(bits.bits(6), Some(0));
    assert_eq!(bits.ue(), Some(0));
    assert_eq!(flags(&mut bits, 2), [false, false]);
    assert!(!bits.more_rbsp_data());
}

#[test]
fn the_sequence_parameter_set_reads_back_field_by_field() {
    let tools = HevcTools::AMP | HevcTools::SAO | HevcTools::LONG_TERM;
    let stream = hevc_parameter_sets(&sequence(Chroma::Yuv444, ColorSpace::DisplayP3), &coding(tools));
    let mut bits = payload(&stream, NalKind::Sps);
    assert_eq!(bits.bits(4), Some(0));
    assert_eq!(bits.bits(3), Some(0));
    assert_eq!(bits.flag(), Some(true));
    skip_profile_tier_level(&mut bits, 0).unwrap();
    assert_eq!(ue_list(&mut bits, 2), [0, 3]);
    assert_eq!(bits.flag(), Some(false));
    assert_eq!(ue_list(&mut bits, 2), [1920, 1088]);
    assert_eq!(bits.flag(), Some(true));
    assert_eq!(ue_list(&mut bits, 4), [0, 0, 0, 8]);
    assert_eq!(ue_list(&mut bits, 3), [0, 0, 12]);
    assert_eq!(bits.flag(), Some(false));
    assert_eq!(ue_list(&mut bits, 3), [3, 0, 0]);
    assert_eq!(ue_list(&mut bits, 6), [0, 2, 0, 3, 3, 3]);
    assert_eq!(flags(&mut bits, 4), [false, true, true, false]);
    assert_eq!(bits.ue(), Some(0));
    assert_eq!(bits.flag(), Some(true));
    assert_eq!(bits.ue(), Some(0));
    assert_eq!(flags(&mut bits, 3), [false, false, true]);
    square_pixels(&mut bits);
    assert_eq!(video_signal(&mut bits), (5, false, 12, 13, 1));
    assert_eq!(flags(&mut bits, 7), [false; 7]);
    assert_eq!(bits.flag(), Some(false));
    assert!(!bits.more_rbsp_data());
}

#[test]
fn sizes_are_written_in_luma_samples_with_the_crop_and_picture_order_width() {
    let stream = hevc_parameter_sets(
        &Sequence {
            references: 1,
            ..sequence(Chroma::Yuv420, ColorSpace::Srgb)
        },
        &HevcCoding {
            log2_max_poc_lsb: 12,
            ..coding(HevcTools::default())
        },
    );
    let mut bits = payload(&stream, NalKind::Sps);
    bits.skip(8).unwrap();
    skip_profile_tier_level(&mut bits, 0).unwrap();
    assert_eq!(ue_list(&mut bits, 4), [0, 1, 1920, 1088]);
    assert_eq!(bits.flag(), Some(true));
    assert_eq!(ue_list(&mut bits, 4), [0, 0, 0, 4]);
    assert_eq!(ue_list(&mut bits, 3), [0, 0, 8]);
    assert_eq!(bits.flag(), Some(false));
    assert_eq!(ue_list(&mut bits, 3), [1, 0, 0]);
}

#[test]
fn usability_information_declares_square_progressive_frames_without_timing() {
    let stream = hevc_parameter_sets(
        &sequence(Chroma::Yuv420, ColorSpace::Srgb),
        &coding(HevcTools::SAO),
    );
    let mut bits = payload(&stream, NalKind::Sps);
    skip_to_vui(&mut bits);
    square_pixels(&mut bits);
    assert_eq!(video_signal(&mut bits), (5, false, 1, 13, 1));
    assert_eq!(flags(&mut bits, 5), [false; 5]);
    assert_eq!(bits.flag(), Some(false));
    assert_eq!(flags(&mut bits, 2), [false, false]);
    assert!(!bits.more_rbsp_data());
}

#[test]
fn required_range_extension_tools_are_signalled_in_the_sequence_parameter_set() {
    let tools = HevcTools::SAO | HevcTools::IMPLICIT_RDPCM | HevcTools::CABAC_BYPASS_ALIGNMENT;
    let stream = hevc_parameter_sets(&sequence(Chroma::Yuv444, ColorSpace::Srgb), &coding(tools));
    let mut bits = payload(&stream, NalKind::Sps);
    bits.skip(8).unwrap();
    skip_profile_tier_level(&mut bits, 0).unwrap();
    ue_list(&mut bits, 2);
    bits.skip(1).unwrap();
    ue_list(&mut bits, 2);
    assert_eq!(bits.flag(), Some(true));
    ue_list(&mut bits, 4 + 3);
    bits.skip(1).unwrap();
    ue_list(&mut bits, 3 + 6);
    assert_eq!(flags(&mut bits, 4), [false, false, true, false]);
    assert_eq!(bits.ue(), Some(0));
    assert_eq!(flags(&mut bits, 4), [false, false, false, true]);
    square_pixels(&mut bits);
    video_signal(&mut bits);
    bits.skip(7).unwrap();
    assert_eq!(flags(&mut bits, 2), [true, true]);
    assert_eq!(bits.bits(7), Some(0));
    assert_eq!(
        flags(&mut bits, 9),
        [false, false, true, false, false, false, false, false, true]
    );
    assert!(!bits.more_rbsp_data());
}

#[test]
fn the_picture_parameter_set_reads_back_field_by_field() {
    let tools = HevcTools::TRANSFORM_SKIP
        | HevcTools::CU_QP_DELTA
        | HevcTools::CABAC_INIT
        | HevcTools::SLICE_CHROMA_QP_OFFSETS
        | HevcTools::LOOP_FILTER_ACROSS_SLICES
        | HevcTools::DEBLOCKING_CONTROL;
    let stream = hevc_parameter_sets(&sequence(Chroma::Yuv420, ColorSpace::Srgb), &coding(tools));
    let mut bits = payload(&stream, NalKind::Pps);
    assert_eq!(ue_list(&mut bits, 2), [0, 0]);
    assert_eq!(flags(&mut bits, 2), [false, false]);
    assert_eq!(bits.bits(3), Some(0));
    assert_eq!(flags(&mut bits, 2), [false, true]);
    assert_eq!(ue_list(&mut bits, 2), [0, 0]);
    assert_eq!(bits.se(), Some(0));
    assert_eq!(flags(&mut bits, 3), [false, true, true]);
    assert_eq!(bits.ue(), Some(0));
    assert_eq!((bits.se(), bits.se()), (Some(0), Some(0)));
    assert_eq!(flags(&mut bits, 6), [true, false, false, false, false, false]);
    assert_eq!(flags(&mut bits, 4), [true, true, false, false]);
    assert_eq!((bits.se(), bits.se()), (Some(0), Some(0)));
    assert_eq!(flags(&mut bits, 2), [false, false]);
    assert_eq!(bits.ue(), Some(0));
    assert_eq!(flags(&mut bits, 2), [false, false]);
    assert!(!bits.more_rbsp_data());
}

#[test]
fn a_picture_parameter_set_without_slice_controls_ends_right_after_its_extension_flag() {
    for cu_qp_delta in [false, true] {
        let tools = if cu_qp_delta {
            HevcTools::TRANSFORM_SKIP | HevcTools::CU_QP_DELTA
        } else {
            HevcTools::TRANSFORM_SKIP
        };
        let rbsp = pps(tools);
        let mut bits = BitReader::new(&rbsp);
        assert_eq!(ue_list(&mut bits, 2), [0, 0]);
        assert_eq!(bits.bits(7), Some(0));
        assert_eq!(ue_list(&mut bits, 2), [0, 0]);
        assert_eq!(bits.se(), Some(0));
        assert_eq!(flags(&mut bits, 3), [false, true, cu_qp_delta]);
        if cu_qp_delta {
            assert_eq!(bits.ue(), Some(0));
        }
        assert_eq!((bits.se(), bits.se()), (Some(0), Some(0)));
        assert_eq!(bits.bits(10), Some(0));
        assert_eq!(bits.ue(), Some(0));
        assert_eq!(bits.bits(2), Some(0));
        assert_eq!(bits.bits(1), Some(1));
        let used = 2 + 7 + 3 + 2 + 1 + u32::from(cu_qp_delta) + 2 + 10 + 1 + 2 + 1;
        let padding = (8 - used % 8) % 8;
        assert_eq!(bits.bits(padding), Some(0));
        assert_eq!(bits.bits(1), None);
    }
}

#[test]
fn tool_sets_combine_and_report_what_they_contain() {
    let tools = HevcTools::AMP | HevcTools::LONG_TERM;
    assert!(tools.contains(HevcTools::AMP));
    assert!(tools.contains(HevcTools::LONG_TERM));
    assert!(tools.contains(HevcTools::AMP | HevcTools::LONG_TERM));
    assert!(!tools.contains(HevcTools::SAO));
    assert!(!tools.has_range_extension());
    assert!((tools | HevcTools::EXTENDED_PRECISION).has_range_extension());
    assert!(HevcTools::default().contains(HevcTools::default()));
}
