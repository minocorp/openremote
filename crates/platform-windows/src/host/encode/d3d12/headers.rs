use openremote_media::{
    Chroma, Codec, ColorSpace, Size,
    bitstream::{H264Coding, HevcCoding, HevcLayout, HevcTools, Sequence},
};

use super::{references::LOG2_MAX_ORDER, tools::H264Tools};

const MACROBLOCK: u32 = 16;
const HEVC_LEVELS: [u8; 13] = [30, 60, 63, 90, 93, 120, 123, 150, 153, 156, 180, 183, 186];
const H264_HIGH_LEVELS: [u8; 20] = [
    10, 9, 11, 12, 13, 20, 21, 22, 30, 31, 32, 40, 41, 42, 50, 51, 52, 60, 61, 62,
];

pub(crate) const HEVC_LAYOUTS: [HevcLayout; 5] = [
    layout([3, 5], [2, 5], 3),
    layout([3, 6], [2, 5], 2),
    layout([3, 6], [2, 5], 4),
    layout([3, 5], [2, 5], 0),
    layout([3, 6], [2, 5], 0),
];

const fn layout(coding: [u8; 2], transform: [u8; 2], depth: u8) -> HevcLayout {
    HevcLayout {
        min_cu_log2: coding[0],
        max_cu_log2: coding[1],
        min_tu_log2: transform[0],
        max_tu_log2: transform[1],
        depth_inter: depth,
        depth_intra: depth,
    }
}

pub(crate) fn level_idc(codec: Codec, d3d12_level: i32) -> Option<u8> {
    let table: &[u8] = match codec {
        Codec::Hevc => &HEVC_LEVELS,
        Codec::H264 => &H264_HIGH_LEVELS,
    };
    usize::try_from(d3d12_level)
        .ok()
        .and_then(|index| table.get(index).copied())
}

pub(crate) fn hevc_coded_size(size: Size, layout: HevcLayout, block: u32) -> Size {
    let block = block.max(1 << layout.min_cu_log2);
    Size::new(size.w.div_ceil(block) * block, size.h.div_ceil(block) * block)
}

pub(crate) fn h264_coded_size(size: Size) -> Size {
    Size::new(
        size.w.next_multiple_of(MACROBLOCK),
        size.h.next_multiple_of(MACROBLOCK),
    )
}

pub(crate) fn sequence(
    size: Size,
    chroma: Chroma,
    level_idc: u8,
    references: u8,
    color: ColorSpace,
) -> Sequence {
    Sequence {
        size,
        chroma,
        level_idc,
        references,
        color,
    }
}

pub(crate) fn hevc_coding(coded: Size, high_tier: bool, layout: HevcLayout, tools: HevcTools) -> HevcCoding {
    HevcCoding {
        coded,
        high_tier,
        layout,
        tools: tools | slice_header_controls(),
        log2_max_poc_lsb: LOG2_MAX_ORDER,
    }
}

pub(crate) fn h264_coding(target: Size, tools: H264Tools) -> H264Coding {
    H264Coding {
        coded: h264_coded_size(target),
        cabac: tools.cabac,
        transform_8x8: tools.transform_8x8,
        log2_max_frame_num: LOG2_MAX_ORDER,
    }
}

fn slice_header_controls() -> HevcTools {
    HevcTools::CU_QP_DELTA
        | HevcTools::CABAC_INIT
        | HevcTools::SLICE_CHROMA_QP_OFFSETS
        | HevcTools::LOOP_FILTER_ACROSS_SLICES
        | HevcTools::DEBLOCKING_CONTROL
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: HevcLayout = HEVC_LAYOUTS[0];

    #[test]
    fn hevc_coded_sizes_round_up_to_the_encoder_block() {
        let cases = [
            (Size::new(1920, 1080), 32, Size::new(1920, 1088)),
            (Size::new(1920, 1080), 16, Size::new(1920, 1088)),
            (Size::new(2560, 1440), 64, Size::new(2560, 1472)),
            (Size::new(1366, 768), 0, Size::new(1368, 768)),
            (Size::new(3840, 2160), 16, Size::new(3840, 2160)),
        ];
        for (size, block, coded) in cases {
            assert_eq!(hevc_coded_size(size, LAYOUT, block), coded, "{size:?} {block}");
        }
    }

    #[test]
    fn h264_pictures_are_coded_in_whole_macroblocks() {
        let cases = [
            (Size::new(1920, 1080), Size::new(1920, 1088)),
            (Size::new(1366, 768), Size::new(1376, 768)),
            (Size::new(1408, 768), Size::new(1408, 768)),
            (Size::new(1280, 720), Size::new(1280, 720)),
        ];
        for (target, coded) in cases {
            assert_eq!(h264_coded_size(target), coded, "{target:?}");
            let tools = H264Tools {
                cabac: true,
                transform_8x8: true,
            };
            assert_eq!(h264_coding(target, tools).coded, coded, "{target:?}");
        }
    }

    #[test]
    fn d3d12_levels_map_onto_level_idc() {
        let cases = [
            (Codec::Hevc, 0, Some(30)),
            (Codec::Hevc, 8, Some(153)),
            (Codec::Hevc, 12, Some(186)),
            (Codec::Hevc, 13, None),
            (Codec::H264, 1, Some(9)),
            (Codec::H264, 12, Some(41)),
            (Codec::H264, 16, Some(52)),
            (Codec::H264, -1, None),
        ];
        for (codec, level, expected) in cases {
            assert_eq!(level_idc(codec, level), expected, "{codec:?} {level}");
        }
    }

    #[test]
    fn every_candidate_layout_keeps_transform_depths_within_the_coding_tree() {
        for layout in HEVC_LAYOUTS {
            let room = layout.max_cu_log2 - layout.min_tu_log2;
            assert!(
                layout.depth_inter <= room && layout.depth_intra <= room,
                "{layout:?}"
            );
            assert!(layout.min_cu_log2 <= layout.max_cu_log2 && layout.min_tu_log2 <= layout.max_tu_log2);
        }
    }

    #[test]
    fn sequences_carry_the_size_level_references_and_colour_space() {
        let sequence = sequence(
            Size::new(1920, 1080),
            Chroma::Yuv420,
            153,
            3,
            ColorSpace::DisplayP3,
        );
        assert_eq!(
            (
                sequence.size,
                sequence.level_idc,
                sequence.references,
                sequence.color
            ),
            (Size::new(1920, 1080), 153, 3, ColorSpace::DisplayP3)
        );
    }

    #[test]
    fn hevc_headers_add_the_slice_header_controls_d3d12_writes_to_the_chosen_tools() {
        let coding = hevc_coding(Size::new(1920, 1088), true, LAYOUT, HevcTools::SAO);
        assert!(coding.tools.contains(HevcTools::SAO | slice_header_controls()));
        assert!(!coding.tools.contains(HevcTools::AMP));
        assert!(coding.high_tier);
        assert_eq!(coding.log2_max_poc_lsb, LOG2_MAX_ORDER);
    }

    #[test]
    fn h264_headers_keep_the_chosen_entropy_coding_and_the_frame_number_width() {
        let coding = h264_coding(
            Size::new(1920, 1080),
            H264Tools {
                cabac: true,
                transform_8x8: false,
            },
        );
        assert!(coding.cabac);
        assert!(!coding.transform_8x8);
        assert_eq!(coding.log2_max_frame_num, LOG2_MAX_ORDER);
    }
}
