use super::{
    dpb::ReferenceFrame,
    params::{PocType, Pps, Sps},
    poc::Counts,
    scaling::ScalingMatrix,
    slice::SliceHeader,
};
use crate::viewer::decode::dxva::{BitFields, UNUSED_ENTRY, picture_entry};

const REFERENCE_FRAMES: usize = 16;
const SLICE_GROUP_MAP: usize = 810;
const SHORT_FORMAT_REVISION: u16 = 3;
const MIN_LEVEL_FOR_8X8_BIPRED: u32 = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C, packed)]
pub(crate) struct H264PictureParameters {
    pub(crate) frame_width_in_mbs_minus1: u16,
    pub(crate) frame_height_in_mbs_minus1: u16,
    pub(crate) curr_pic: u8,
    pub(crate) num_ref_frames: u8,
    pub(crate) bit_fields: u16,
    pub(crate) bit_depth_luma_minus8: u8,
    pub(crate) bit_depth_chroma_minus8: u8,
    pub(crate) reserved16_bits: u16,
    pub(crate) status_report_feedback_number: u32,
    pub(crate) ref_frame_list: [u8; REFERENCE_FRAMES],
    pub(crate) curr_field_order_cnt: [i32; 2],
    pub(crate) field_order_cnt_list: [[i32; 2]; REFERENCE_FRAMES],
    pub(crate) pic_init_qs_minus26: i8,
    pub(crate) chroma_qp_index_offset: i8,
    pub(crate) second_chroma_qp_index_offset: i8,
    pub(crate) continuation_flag: u8,
    pub(crate) pic_init_qp_minus26: i8,
    pub(crate) num_ref_idx_l0_active_minus1: u8,
    pub(crate) num_ref_idx_l1_active_minus1: u8,
    pub(crate) reserved8_bits_a: u8,
    pub(crate) frame_num_list: [u16; REFERENCE_FRAMES],
    pub(crate) used_for_reference_flags: u32,
    pub(crate) non_existing_frame_flags: u16,
    pub(crate) frame_num: u16,
    pub(crate) log2_max_frame_num_minus4: u8,
    pub(crate) pic_order_cnt_type: u8,
    pub(crate) log2_max_pic_order_cnt_lsb_minus4: u8,
    pub(crate) delta_pic_order_always_zero_flag: u8,
    pub(crate) direct_8x8_inference_flag: u8,
    pub(crate) entropy_coding_mode_flag: u8,
    pub(crate) pic_order_present_flag: u8,
    pub(crate) num_slice_groups_minus1: u8,
    pub(crate) slice_group_map_type: u8,
    pub(crate) deblocking_filter_control_present_flag: u8,
    pub(crate) redundant_pic_cnt_present_flag: u8,
    pub(crate) reserved8_bits_b: u8,
    pub(crate) slice_group_change_rate_minus1: u16,
    pub(crate) slice_group_map: [u8; SLICE_GROUP_MAP],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C, packed)]
pub(crate) struct H264QuantizationMatrix {
    pub(crate) scaling_lists4x4: [[u8; 16]; 6],
    pub(crate) scaling_lists8x8: [[u8; 64]; 2],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Picture<'a> {
    pub(crate) sps: &'a Sps,
    pub(crate) pps: &'a Pps,
    pub(crate) header: &'a SliceHeader,
    pub(crate) intra: bool,
    pub(crate) counts: Counts,
    pub(crate) target: usize,
    pub(crate) frames: &'a [ReferenceFrame],
    pub(crate) feedback: u32,
}

fn byte(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

fn half(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

fn signed(value: i32) -> i8 {
    i8::try_from(value).unwrap_or(0)
}

#[derive(Debug, Clone, Copy)]
struct References {
    entries: [u8; REFERENCE_FRAMES],
    counts: [[i32; 2]; REFERENCE_FRAMES],
    numbers: [u16; REFERENCE_FRAMES],
    used: u32,
    missing: u16,
}

fn references(frames: &[ReferenceFrame], target: usize) -> References {
    let mut references = References {
        entries: [UNUSED_ENTRY; REFERENCE_FRAMES],
        counts: [[0; 2]; REFERENCE_FRAMES],
        numbers: [0; REFERENCE_FRAMES],
        used: 0,
        missing: 0,
    };
    for (index, frame) in frames.iter().take(REFERENCE_FRAMES).enumerate() {
        references.entries[index] = picture_entry(frame.slot.unwrap_or(target), frame.long_term.is_some());
        references.counts[index] = [frame.top, frame.bottom];
        references.numbers[index] = half(frame.long_term.unwrap_or(frame.frame_num));
        references.used |= 0b11 << (2 * index);
        if frame.slot.is_none() {
            references.missing |= 1 << index;
        }
    }
    references
}

pub(crate) fn picture_parameters(picture: &Picture<'_>) -> H264PictureParameters {
    let Picture { sps, pps, header, .. } = *picture;
    let references = references(picture.frames, picture.target);
    let (poc_type, log2_max_lsb, always_zero) = match &sps.poc {
        PocType::Lsb { log2_max_lsb } => (0, log2_max_lsb - 4, false),
        PocType::Deltas { always_zero, .. } => (1, 0, *always_zero),
        PocType::Frames => (2, 0, false),
    };
    let frame_height_in_mbs = sps.height_in_map_units * if sps.frame_mbs_only { 1 } else { 2 };
    H264PictureParameters {
        frame_width_in_mbs_minus1: half(sps.width_in_mbs - 1),
        frame_height_in_mbs_minus1: half(frame_height_in_mbs - 1),
        curr_pic: picture_entry(picture.target, false),
        num_ref_frames: byte(sps.max_num_ref_frames),
        bit_fields: BitFields::default()
            .flag(false)
            .flag(false)
            .flag(false)
            .flag(false)
            .field(sps.chroma_format_idc, 2)
            .flag(header.nal.is_reference())
            .flag(pps.constrained_intra_pred)
            .flag(pps.weighted_pred)
            .field(pps.weighted_bipred_idc, 2)
            .flag(true)
            .flag(sps.frame_mbs_only)
            .flag(pps.transform_8x8_mode)
            .flag(sps.level_idc >= MIN_LEVEL_FOR_8X8_BIPRED)
            .flag(picture.intra)
            .half_word(),
        bit_depth_luma_minus8: byte(sps.bit_depth_luma - 8),
        bit_depth_chroma_minus8: byte(sps.bit_depth_chroma - 8),
        reserved16_bits: SHORT_FORMAT_REVISION,
        status_report_feedback_number: picture.feedback,
        ref_frame_list: references.entries,
        curr_field_order_cnt: [picture.counts.top, picture.counts.bottom],
        field_order_cnt_list: references.counts,
        pic_init_qs_minus26: signed(pps.pic_init_qs_minus26),
        chroma_qp_index_offset: signed(pps.chroma_qp_index_offset),
        second_chroma_qp_index_offset: signed(pps.second_chroma_qp_index_offset),
        continuation_flag: 1,
        pic_init_qp_minus26: signed(pps.pic_init_qp_minus26),
        num_ref_idx_l0_active_minus1: byte(pps.num_ref_idx_l0_default_active_minus1),
        num_ref_idx_l1_active_minus1: byte(pps.num_ref_idx_l1_default_active_minus1),
        reserved8_bits_a: 0,
        frame_num_list: references.numbers,
        used_for_reference_flags: references.used,
        non_existing_frame_flags: references.missing,
        frame_num: half(header.frame_num),
        log2_max_frame_num_minus4: byte(sps.log2_max_frame_num - 4),
        pic_order_cnt_type: poc_type,
        log2_max_pic_order_cnt_lsb_minus4: byte(log2_max_lsb),
        delta_pic_order_always_zero_flag: u8::from(always_zero),
        direct_8x8_inference_flag: u8::from(sps.direct_8x8_inference),
        entropy_coding_mode_flag: u8::from(pps.entropy_coding_mode),
        pic_order_present_flag: u8::from(pps.bottom_field_pic_order_in_frame_present),
        num_slice_groups_minus1: 0,
        slice_group_map_type: 0,
        deblocking_filter_control_present_flag: u8::from(pps.deblocking_filter_control_present),
        redundant_pic_cnt_present_flag: u8::from(pps.redundant_pic_cnt_present),
        reserved8_bits_b: 0,
        slice_group_change_rate_minus1: 0,
        slice_group_map: [0; SLICE_GROUP_MAP],
    }
}

pub(crate) fn quantization_matrix(matrix: &ScalingMatrix) -> H264QuantizationMatrix {
    H264QuantizationMatrix {
        scaling_lists4x4: matrix.lists4x4,
        scaling_lists8x8: [matrix.lists8x8[0], matrix.lists8x8[1]],
    }
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;

    #[test]
    fn structures_match_the_packed_dxva_layouts() {
        assert_eq!(size_of::<H264PictureParameters>(), 1040);
        assert_eq!(size_of::<H264QuantizationMatrix>(), 224);
        let offsets = [
            (offset_of!(H264PictureParameters, bit_fields), 6),
            (
                offset_of!(H264PictureParameters, status_report_feedback_number),
                12,
            ),
            (offset_of!(H264PictureParameters, ref_frame_list), 16),
            (offset_of!(H264PictureParameters, curr_field_order_cnt), 32),
            (offset_of!(H264PictureParameters, field_order_cnt_list), 40),
            (offset_of!(H264PictureParameters, pic_init_qs_minus26), 168),
            (offset_of!(H264PictureParameters, frame_num_list), 176),
            (offset_of!(H264PictureParameters, used_for_reference_flags), 208),
            (offset_of!(H264PictureParameters, frame_num), 214),
            (
                offset_of!(H264PictureParameters, slice_group_change_rate_minus1),
                228,
            ),
            (offset_of!(H264PictureParameters, slice_group_map), 230),
        ];
        for (actual, expected) in offsets {
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn reference_frames_carry_slots_counts_numbers_and_flags() {
        let frames = [
            ReferenceFrame {
                slot: Some(2),
                frame_num: 7,
                top: 14,
                bottom: 14,
                long_term: None,
            },
            ReferenceFrame {
                slot: Some(0),
                frame_num: 1,
                top: 2,
                bottom: 3,
                long_term: Some(4),
            },
            ReferenceFrame {
                slot: None,
                frame_num: 6,
                top: 0,
                bottom: 0,
                long_term: None,
            },
        ];
        let references = references(&frames, 5);
        assert_eq!(references.entries[..4], [2, 0x80, 5, UNUSED_ENTRY]);
        assert_eq!(references.counts[..2], [[14, 14], [2, 3]]);
        assert_eq!(references.numbers[..3], [7, 4, 6]);
        assert_eq!(references.used, 0b11_1111);
        assert_eq!(references.missing, 0b100);
    }

    #[test]
    fn the_quantization_matrix_keeps_the_luma_8x8_lists() {
        let mut matrix = ScalingMatrix::flat();
        matrix.lists8x8[1] = [3; 64];
        matrix.lists8x8[2] = [9; 64];
        let quantization = quantization_matrix(&matrix);
        assert_eq!(quantization.scaling_lists8x8[1], [3; 64]);
        assert_eq!(quantization.scaling_lists4x4, [[16; 16]; 6]);
    }
}
