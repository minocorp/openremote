use super::*;
use crate::{
    bitstream::{
        annexb::{NalKind, nal_units},
        reader::BitReader,
        sps::SpsFormat,
    },
    types::{Codec, ColorSpace},
};

const CODING: H264Coding = H264Coding {
    coded: Size::new(1920, 1088),
    cabac: true,
    transform_8x8: true,
    log2_max_frame_num: 16,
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

fn payload(stream: &[u8], wanted: NalKind) -> BitReader {
    let nal = nal_units(stream)
        .find(|nal| NalKind::of(Codec::H264, nal) == wanted)
        .unwrap();
    BitReader::new(&nal[1..])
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
    bits.skip(24).unwrap();
    ue_list(bits, 4);
    bits.skip(2).unwrap();
    ue_list(bits, 3);
    bits.skip(1).unwrap();
    ue_list(bits, 2);
    bits.skip(2).unwrap();
    assert_eq!(bits.flag(), Some(true));
    ue_list(bits, 4);
    assert_eq!(bits.flag(), Some(true));
}

#[test]
fn parameter_sets_carry_the_requested_chroma_at_eight_bits() {
    for chroma in [Chroma::Yuv420, Chroma::Yuv444] {
        let stream = h264_parameter_sets(&sequence(chroma, ColorSpace::Srgb), &CODING);
        assert_eq!(
            SpsFormat::find_in_annexb(Codec::H264, &stream),
            Some(SpsFormat { chroma, bit_depth: 8 }),
            "{chroma:?}"
        );
    }
}

#[test]
fn sequence_and_picture_parameter_sets_are_separate_nal_units_in_decoding_order() {
    let stream = h264_parameter_sets(&sequence(Chroma::Yuv420, ColorSpace::Srgb), &CODING);
    let kinds: Vec<NalKind> = nal_units(&stream)
        .map(|nal| NalKind::of(Codec::H264, nal))
        .collect();
    assert_eq!(kinds, [NalKind::Sps, NalKind::Pps]);
    let headers: Vec<u8> = nal_units(&stream).map(|nal| nal[0]).collect();
    assert_eq!(headers, [0x67, 0x68]);
}

#[test]
fn the_sequence_parameter_set_reads_back_field_by_field() {
    let stream = h264_parameter_sets(&sequence(Chroma::Yuv420, ColorSpace::Srgb), &CODING);
    let mut bits = payload(&stream, NalKind::Sps);
    assert_eq!(bits.bits(8), Some(100));
    assert_eq!(bits.bits(8), Some(0b0000_1100));
    assert_eq!(bits.bits(8), Some(153));
    assert_eq!(ue_list(&mut bits, 4), [0, 1, 0, 0]);
    assert_eq!(flags(&mut bits, 2), [false, false]);
    assert_eq!(ue_list(&mut bits, 3), [12, 2, 3]);
    assert_eq!(bits.flag(), Some(false));
    assert_eq!(ue_list(&mut bits, 2), [119, 67]);
    assert_eq!(flags(&mut bits, 3), [true, true, true]);
    assert_eq!(ue_list(&mut bits, 4), [0, 0, 0, 4]);
    assert_eq!(bits.flag(), Some(true));
    square_pixels(&mut bits);
    assert_eq!(video_signal(&mut bits), (5, false, 1, 13, 1));
    assert_eq!(flags(&mut bits, 5), [false; 5]);
    assert_eq!(flags(&mut bits, 2), [true, true]);
    assert_eq!(ue_list(&mut bits, 6), [0, 0, 15, 15, 0, 3]);
    assert!(!bits.more_rbsp_data());
}

#[test]
fn usability_information_promises_low_delay_and_unrestricted_motion_without_timing() {
    for references in [1, 3] {
        let stream = h264_parameter_sets(
            &Sequence {
                references,
                ..sequence(Chroma::Yuv420, ColorSpace::Srgb)
            },
            &CODING,
        );
        let mut bits = payload(&stream, NalKind::Sps);
        skip_to_vui(&mut bits);
        square_pixels(&mut bits);
        video_signal(&mut bits);
        assert_eq!(bits.flag(), Some(false));
        assert_eq!(bits.flag(), Some(false), "timing {references}");
        assert_eq!(flags(&mut bits, 3), [false; 3]);
        assert_eq!(bits.flag(), Some(true));
        assert_eq!(bits.flag(), Some(true));
        assert_eq!(ue_list(&mut bits, 2), [0, 0]);
        assert_eq!(ue_list(&mut bits, 2), [15, 15], "motion vectors {references}");
        assert_eq!(
            ue_list(&mut bits, 2),
            [0, u32::from(references)],
            "reordering {references}"
        );
        assert!(!bits.more_rbsp_data());
    }
}

#[test]
fn only_the_high_profile_carries_the_constrained_high_flags() {
    let cases = [(Chroma::Yuv420, 100, 0b0000_1100, 1), (Chroma::Yuv444, 244, 0, 3)];
    for (chroma, profile_idc, constraints, chroma_format_idc) in cases {
        let stream = h264_parameter_sets(&sequence(chroma, ColorSpace::Srgb), &CODING);
        let mut bits = payload(&stream, NalKind::Sps);
        assert_eq!(bits.bits(8), Some(profile_idc), "{chroma:?}");
        assert_eq!(bits.bits(8), Some(constraints), "{chroma:?}");
        bits.skip(8).unwrap();
        assert_eq!(ue_list(&mut bits, 2), [0, chroma_format_idc]);
        if chroma_format_idc == 3 {
            assert_eq!(bits.flag(), Some(false));
        }
    }
}

#[test]
fn the_picture_parameter_set_reads_back_field_by_field() {
    for (cabac, transform_8x8) in [(true, true), (false, false), (true, false)] {
        let stream = h264_parameter_sets(
            &sequence(Chroma::Yuv420, ColorSpace::Srgb),
            &H264Coding {
                cabac,
                transform_8x8,
                ..CODING
            },
        );
        let mut bits = payload(&stream, NalKind::Pps);
        assert_eq!(ue_list(&mut bits, 2), [0, 0]);
        assert_eq!(flags(&mut bits, 2), [cabac, false]);
        assert_eq!(ue_list(&mut bits, 3), [0, 0, 0]);
        assert_eq!(bits.flag(), Some(false));
        assert_eq!(bits.bits(2), Some(0));
        assert_eq!((bits.se(), bits.se(), bits.se()), (Some(0), Some(0), Some(0)));
        assert_eq!(flags(&mut bits, 5), [true, false, false, transform_8x8, false]);
        assert_eq!(bits.se(), Some(0));
        assert!(!bits.more_rbsp_data());
    }
}

#[test]
fn colour_primaries_follow_the_colour_space_and_the_rest_of_the_signal_is_fixed() {
    for (color, primaries) in [(ColorSpace::Srgb, 1), (ColorSpace::DisplayP3, 12)] {
        let stream = h264_parameter_sets(&sequence(Chroma::Yuv420, color), &CODING);
        let mut bits = payload(&stream, NalKind::Sps);
        skip_to_vui(&mut bits);
        square_pixels(&mut bits);
        assert_eq!(video_signal(&mut bits), (5, false, primaries, 13, 1), "{color:?}");
    }
}

#[test]
fn pictures_are_coded_in_whole_macroblocks_and_cropped_back() {
    let cases = [
        (
            Size::new(1920, 1080),
            Size::new(1920, 1080),
            [119, 67],
            Some([0, 4]),
        ),
        (Size::new(1366, 768), Size::new(1366, 768), [85, 47], Some([5, 0])),
        (
            Size::new(1366, 768),
            Size::new(1408, 768),
            [87, 47],
            Some([21, 0]),
        ),
        (Size::new(1280, 720), Size::new(1280, 720), [79, 44], None),
    ];
    for (size, coded, macroblocks, crop) in cases {
        let stream = h264_parameter_sets(
            &Sequence {
                size,
                ..sequence(Chroma::Yuv420, ColorSpace::Srgb)
            },
            &H264Coding { coded, ..CODING },
        );
        let mut bits = payload(&stream, NalKind::Sps);
        bits.skip(24).unwrap();
        ue_list(&mut bits, 4);
        bits.skip(2).unwrap();
        ue_list(&mut bits, 3);
        bits.skip(1).unwrap();
        assert_eq!(ue_list(&mut bits, 2), macroblocks, "{size:?} {coded:?}");
        bits.skip(2).unwrap();
        assert_eq!(bits.flag(), Some(crop.is_some()));
        if let Some([right, bottom]) = crop {
            assert_eq!(ue_list(&mut bits, 4), [0, right, 0, bottom], "{size:?} {coded:?}");
        }
    }
}
