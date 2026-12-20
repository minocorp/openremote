use openremote_media::{Chroma, bitstream::chroma_format_idc};

use super::{gop::Slot, sys};
use crate::{
    encode::rate::RateControl,
    headers::{Coding, HevcTools, LOG2_MAX_FRAME_NUM, h264_level_idc, hevc_level_idc},
};

const WINDOW_MS: u32 = 1000;
const INIT_QP: u8 = 26;
const H264_SLICE_P: u8 = 0;
const H264_SLICE_I: u8 = 2;
const HEVC_SLICE_P: u8 = 1;
const HEVC_SLICE_I: u8 = 2;
const HEVC_CODING_I: u32 = 1;
const HEVC_CODING_P: u32 = 2;
const HEVC_NAL_TRAIL_R: u8 = 1;
const HEVC_NAL_IDR_W_RADL: u8 = 19;
const HEVC_PROFILE_MAIN: u8 = 1;
const HEVC_PROFILE_RANGE_EXTENSIONS: u8 = 4;
const NO_COLLOCATED_PICTURE: u8 = 0xff;
const MAX_MERGE_CANDIDATES: u8 = 5;
const MACROBLOCK: u32 = 16;
const FRAME_RATE_DENOMINATOR_SHIFT: u32 = 16;
const BIT_LENGTH_PER_BYTE: u32 = 8;
const POCS_PER_FRAME_H264: i32 = 2;

type H264SequenceBits = sys::_VAEncSequenceParameterBufferH264__bindgen_ty_1__bindgen_ty_1;
type H264PictureBits = sys::_VAEncPictureParameterBufferH264__bindgen_ty_1__bindgen_ty_1;
type HevcSequenceBits = sys::_VAEncSequenceParameterBufferHEVC__bindgen_ty_1__bindgen_ty_1;
type HevcPictureBits = sys::_VAEncPictureParameterBufferHEVC__bindgen_ty_1__bindgen_ty_1;
type HevcSliceBits = sys::_VAEncSliceParameterBufferHEVC__bindgen_ty_1__bindgen_ty_1;

fn fill<T: Default>(set: impl FnOnce(&mut T)) -> T {
    let mut bits = T::default();
    set(&mut bits);
    bits
}

fn narrow16(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

fn narrow8(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

fn invalid_h264_picture() -> sys::VAPictureH264 {
    sys::VAPictureH264 {
        picture_id: sys::VA_INVALID_SURFACE,
        flags: sys::VA_PICTURE_H264_INVALID,
        ..Default::default()
    }
}

fn invalid_hevc_picture() -> sys::VAPictureHEVC {
    sys::VAPictureHEVC {
        picture_id: sys::VA_INVALID_SURFACE,
        flags: sys::VA_PICTURE_HEVC_INVALID,
        ..Default::default()
    }
}

fn h264_picture_of(slot: Slot, surface: u32, reference: bool) -> sys::VAPictureH264 {
    let order = i32::try_from(slot.index)
        .unwrap_or(i32::MAX)
        .wrapping_mul(POCS_PER_FRAME_H264);
    sys::VAPictureH264 {
        picture_id: surface,
        frame_idx: u32::from(slot.frame_num()),
        flags: if reference {
            sys::VA_PICTURE_H264_SHORT_TERM_REFERENCE
        } else {
            0
        },
        TopFieldOrderCnt: order,
        BottomFieldOrderCnt: order,
        ..Default::default()
    }
}

fn hevc_picture_of(slot: Slot, surface: u32, flags: u32) -> sys::VAPictureHEVC {
    sys::VAPictureHEVC {
        picture_id: surface,
        pic_order_cnt: i32::try_from(slot.index).unwrap_or(i32::MAX),
        flags,
        ..Default::default()
    }
}

pub(super) fn h264_sequence(coding: Coding, rate: RateControl) -> sys::VAEncSequenceParameterBufferH264 {
    let coded = coding.coded_size();
    let crop = coding.crop();
    sys::VAEncSequenceParameterBufferH264 {
        level_idc: h264_level_idc(coding),
        ip_period: 1,
        bits_per_second: rate.bitrate,
        max_num_ref_frames: 1,
        picture_width_in_mbs: narrow16(coded.w / MACROBLOCK),
        picture_height_in_mbs: narrow16(coded.h / MACROBLOCK),
        seq_fields: sys::_VAEncSequenceParameterBufferH264__bindgen_ty_1 {
            bits: fill::<H264SequenceBits>(|bits| {
                bits.set_chroma_format_idc(chroma_format_idc(coding.chroma));
                bits.set_frame_mbs_only_flag(1);
                bits.set_direct_8x8_inference_flag(1);
                bits.set_log2_max_frame_num_minus4(u32::from(LOG2_MAX_FRAME_NUM - 4));
                bits.set_pic_order_cnt_type(2);
            }),
        },
        frame_cropping_flag: u8::from(crop.is_some()),
        frame_crop_right_offset: crop.map_or(0, |crop| crop.right),
        frame_crop_bottom_offset: crop.map_or(0, |crop| crop.bottom),
        ..Default::default()
    }
}

pub(super) fn h264_picture(
    slot: Slot,
    recon: u32,
    reference: Option<u32>,
    coded_buffer: u32,
) -> sys::VAEncPictureParameterBufferH264 {
    let mut references = [invalid_h264_picture(); 16];
    if let (Some(surface), Some(previous)) = (reference, slot.previous()) {
        references[0] = h264_picture_of(previous, surface, true);
    }
    sys::VAEncPictureParameterBufferH264 {
        CurrPic: h264_picture_of(slot, recon, false),
        ReferenceFrames: references,
        coded_buf: coded_buffer,
        frame_num: slot.frame_num(),
        pic_init_qp: INIT_QP,
        pic_fields: sys::_VAEncPictureParameterBufferH264__bindgen_ty_1 {
            bits: fill::<H264PictureBits>(|bits| {
                bits.set_idr_pic_flag(u32::from(slot.idr));
                bits.set_reference_pic_flag(1);
                bits.set_entropy_coding_mode_flag(1);
                bits.set_transform_8x8_mode_flag(1);
                bits.set_deblocking_filter_control_present_flag(1);
            }),
        },
        ..Default::default()
    }
}

pub(super) fn h264_slice(
    slot: Slot,
    coding: Coding,
    reference: Option<u32>,
) -> sys::VAEncSliceParameterBufferH264 {
    let coded = coding.coded_size();
    let mut list0 = [invalid_h264_picture(); 32];
    if let (Some(surface), Some(previous)) = (reference, slot.previous()) {
        list0[0] = h264_picture_of(previous, surface, true);
    }
    sys::VAEncSliceParameterBufferH264 {
        num_macroblocks: (coded.w / MACROBLOCK) * (coded.h / MACROBLOCK),
        macroblock_info: sys::VA_INVALID_ID,
        slice_type: if slot.idr { H264_SLICE_I } else { H264_SLICE_P },
        idr_pic_id: slot.idr_pic_id,
        RefPicList0: list0,
        RefPicList1: [invalid_h264_picture(); 32],
        ..Default::default()
    }
}

pub(super) fn hevc_sequence(
    coding: Coding,
    tools: HevcTools,
    rate: RateControl,
) -> sys::VAEncSequenceParameterBufferHEVC {
    let coded = coding.coded_size();
    sys::VAEncSequenceParameterBufferHEVC {
        general_profile_idc: if coding.chroma == Chroma::Yuv444 {
            HEVC_PROFILE_RANGE_EXTENSIONS
        } else {
            HEVC_PROFILE_MAIN
        },
        general_level_idc: hevc_level_idc(coding),
        ip_period: 1,
        bits_per_second: rate.bitrate,
        pic_width_in_luma_samples: narrow16(coded.w),
        pic_height_in_luma_samples: narrow16(coded.h),
        seq_fields: sys::_VAEncSequenceParameterBufferHEVC__bindgen_ty_1 {
            bits: fill::<HevcSequenceBits>(|bits| {
                bits.set_chroma_format_idc(chroma_format_idc(coding.chroma));
                bits.set_amp_enabled_flag(u32::from(tools.amp));
                bits.set_sample_adaptive_offset_enabled_flag(u32::from(tools.sao));
                bits.set_low_delay_seq(1);
            }),
        },
        log2_min_luma_coding_block_size_minus3: narrow8(tools.log2_min_cb - 3),
        log2_diff_max_min_luma_coding_block_size: narrow8(tools.log2_ctb - tools.log2_min_cb),
        log2_min_transform_block_size_minus2: narrow8(tools.log2_min_tb - 2),
        log2_diff_max_min_transform_block_size: narrow8(tools.log2_max_tb - tools.log2_min_tb),
        max_transform_hierarchy_depth_inter: narrow8(tools.max_transform_depth_inter),
        max_transform_hierarchy_depth_intra: narrow8(tools.max_transform_depth_intra),
        ..Default::default()
    }
}

pub(super) fn hevc_picture(
    slot: Slot,
    tools: HevcTools,
    recon: u32,
    reference: Option<u32>,
    coded_buffer: u32,
) -> sys::VAEncPictureParameterBufferHEVC {
    let mut references = [invalid_hevc_picture(); 15];
    if let (Some(surface), Some(previous)) = (reference, slot.previous()) {
        references[0] = hevc_picture_of(previous, surface, sys::VA_PICTURE_HEVC_RPS_ST_CURR_BEFORE);
    }
    sys::VAEncPictureParameterBufferHEVC {
        decoded_curr_pic: hevc_picture_of(slot, recon, 0),
        reference_frames: references,
        coded_buf: coded_buffer,
        collocated_ref_pic_index: NO_COLLOCATED_PICTURE,
        pic_init_qp: INIT_QP,
        nal_unit_type: if slot.idr {
            HEVC_NAL_IDR_W_RADL
        } else {
            HEVC_NAL_TRAIL_R
        },
        pic_fields: sys::_VAEncPictureParameterBufferHEVC__bindgen_ty_1 {
            bits: fill::<HevcPictureBits>(|bits| {
                bits.set_idr_pic_flag(u32::from(slot.idr));
                bits.set_coding_type(if slot.idr { HEVC_CODING_I } else { HEVC_CODING_P });
                bits.set_reference_pic_flag(1);
                bits.set_transform_skip_enabled_flag(u32::from(tools.transform_skip));
                bits.set_cu_qp_delta_enabled_flag(u32::from(tools.cu_qp_delta));
            }),
        },
        ..Default::default()
    }
}

pub(super) fn hevc_slice(
    slot: Slot,
    coding: Coding,
    tools: HevcTools,
    reference: Option<u32>,
) -> sys::VAEncSliceParameterBufferHEVC {
    let coded = coding.coded_size();
    let tree = 1u32 << tools.log2_ctb;
    let mut list0 = [invalid_hevc_picture(); 15];
    if let (Some(surface), Some(previous)) = (reference, slot.previous()) {
        list0[0] = hevc_picture_of(previous, surface, sys::VA_PICTURE_HEVC_RPS_ST_CURR_BEFORE);
    }
    sys::VAEncSliceParameterBufferHEVC {
        num_ctu_in_slice: coded.w.div_ceil(tree) * coded.h.div_ceil(tree),
        slice_type: if slot.idr { HEVC_SLICE_I } else { HEVC_SLICE_P },
        ref_pic_list0: list0,
        ref_pic_list1: [invalid_hevc_picture(); 15],
        max_num_merge_cand: MAX_MERGE_CANDIDATES,
        slice_fields: sys::_VAEncSliceParameterBufferHEVC__bindgen_ty_1 {
            bits: fill::<HevcSliceBits>(|bits| {
                bits.set_last_slice_of_pic_flag(1);
                bits.set_slice_sao_luma_flag(u32::from(tools.sao));
                bits.set_slice_sao_chroma_flag(u32::from(tools.sao));
                bits.set_collocated_from_l0_flag(1);
            }),
        },
        ..Default::default()
    }
}

pub(super) fn rate_control(rate: RateControl) -> sys::VAEncMiscParameterRateControl {
    sys::VAEncMiscParameterRateControl {
        bits_per_second: rate.bitrate,
        target_percentage: 100,
        window_size: WINDOW_MS,
        ..Default::default()
    }
}

pub(super) fn hrd(rate: RateControl) -> sys::VAEncMiscParameterHRD {
    sys::VAEncMiscParameterHRD {
        initial_buffer_fullness: rate.vbv_bits,
        buffer_size: rate.vbv_bits,
        ..Default::default()
    }
}

pub(super) fn frame_rate(fps: u32) -> sys::VAEncMiscParameterFrameRate {
    sys::VAEncMiscParameterFrameRate {
        framerate: fps | (1 << FRAME_RATE_DENOMINATOR_SHIFT),
        ..Default::default()
    }
}

pub(super) fn packed_header(
    kind: sys::VAEncPackedHeaderType,
    bytes: &[u8],
) -> sys::VAEncPackedHeaderParameterBuffer {
    sys::VAEncPackedHeaderParameterBuffer {
        type_: kind,
        bit_length: u32::try_from(bytes.len())
            .unwrap_or(u32::MAX)
            .saturating_mul(BIT_LENGTH_PER_BYTE),
        has_emulation_bytes: 1,
        ..Default::default()
    }
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
    use openremote_media::{Codec, ColorSpace, Size};

    use super::*;
    use crate::encode::vaapi::gop::Gop;

    fn coding(codec: Codec, chroma: Chroma) -> Coding {
        Coding {
            codec,
            chroma,
            size: Size::new(1920, 1080),
            fps: 60,
            color: ColorSpace::Srgb,
        }
    }

    fn rate() -> RateControl {
        RateControl::new(20_000_000, 60)
    }

    fn first_two_slots() -> (Slot, Slot) {
        let mut gop = Gop::default();
        (gop.next(true), gop.next(false))
    }

    #[test]
    fn the_h264_sequence_describes_the_coded_size_the_crop_and_the_picture_order_mode() {
        let sequence = h264_sequence(coding(Codec::H264, Chroma::Yuv420), rate());
        assert_eq!(
            (sequence.picture_width_in_mbs, sequence.picture_height_in_mbs),
            (120, 68)
        );
        assert_eq!(sequence.frame_cropping_flag, 1);
        assert_eq!(
            (
                sequence.frame_crop_right_offset,
                sequence.frame_crop_bottom_offset
            ),
            (0, 4)
        );
        assert_eq!(sequence.bits_per_second, 20_000_000);
        assert_eq!(
            (
                sequence.intra_period,
                sequence.intra_idr_period,
                sequence.ip_period
            ),
            (0, 0, 1)
        );
        assert_eq!(sequence.max_num_ref_frames, 1);
        let bits = unsafe { sequence.seq_fields.bits };
        assert_eq!(bits.chroma_format_idc(), 1);
        assert_eq!(bits.pic_order_cnt_type(), 2);
        assert_eq!(
            bits.log2_max_frame_num_minus4(),
            u32::from(LOG2_MAX_FRAME_NUM - 4)
        );
        assert_eq!(bits.frame_mbs_only_flag(), 1);
    }

    #[test]
    fn an_h264_idr_picture_has_no_references_and_a_p_picture_points_at_the_last_reconstruction() {
        let (idr, p) = first_two_slots();
        let first = h264_picture(idr, 10, None, 99);
        assert_eq!(first.CurrPic.picture_id, 10);
        assert!(
            first
                .ReferenceFrames
                .iter()
                .all(|picture| picture.flags == sys::VA_PICTURE_H264_INVALID)
        );
        assert_eq!(unsafe { first.pic_fields.bits }.idr_pic_flag(), 1);
        let second = h264_picture(p, 11, Some(10), 99);
        assert_eq!(second.ReferenceFrames[0].picture_id, 10);
        assert_eq!(
            second.ReferenceFrames[0].flags,
            sys::VA_PICTURE_H264_SHORT_TERM_REFERENCE
        );
        assert_eq!(second.CurrPic.TopFieldOrderCnt, 2);
        assert_eq!(second.frame_num, 1);
        assert_eq!(unsafe { second.pic_fields.bits }.idr_pic_flag(), 0);
        assert_eq!(second.coded_buf, 99);
    }

    #[test]
    fn h264_slices_cover_the_whole_picture_and_choose_i_or_p() {
        let (idr, p) = first_two_slots();
        let coding = coding(Codec::H264, Chroma::Yuv420);
        let first = h264_slice(idr, coding, None);
        assert_eq!(first.num_macroblocks, 120 * 68);
        assert_eq!(first.slice_type, H264_SLICE_I);
        let second = h264_slice(p, coding, Some(7));
        assert_eq!(second.slice_type, H264_SLICE_P);
        assert_eq!(second.RefPicList0[0].picture_id, 7);
        assert_eq!(second.RefPicList0[1].flags, sys::VA_PICTURE_H264_INVALID);
    }

    #[test]
    fn the_hevc_sequence_mirrors_the_parameter_set_tools() {
        let tools = HevcTools {
            amp: true,
            ..HevcTools::default()
        };
        let main = hevc_sequence(coding(Codec::Hevc, Chroma::Yuv420), tools, rate());
        assert_eq!(main.general_profile_idc, HEVC_PROFILE_MAIN);
        assert_eq!(
            (main.pic_width_in_luma_samples, main.pic_height_in_luma_samples),
            (1920, 1088)
        );
        assert_eq!(main.log2_min_luma_coding_block_size_minus3, 0);
        assert_eq!(main.log2_diff_max_min_luma_coding_block_size, 2);
        assert_eq!(main.log2_diff_max_min_transform_block_size, 3);
        let bits = unsafe { main.seq_fields.bits };
        assert_eq!(bits.amp_enabled_flag(), 1);
        assert_eq!(bits.sample_adaptive_offset_enabled_flag(), 0);
        assert_eq!(bits.strong_intra_smoothing_enabled_flag(), 0);
        assert_eq!(bits.sps_temporal_mvp_enabled_flag(), 0);
        let rext = hevc_sequence(coding(Codec::Hevc, Chroma::Yuv444), tools, rate());
        assert_eq!(rext.general_profile_idc, HEVC_PROFILE_RANGE_EXTENSIONS);
        assert_eq!(unsafe { rext.seq_fields.bits }.chroma_format_idc(), 3);
    }

    #[test]
    fn hevc_pictures_pick_the_nal_type_the_coding_type_and_the_reference() {
        let (idr, p) = first_two_slots();
        let tools = HevcTools::default();
        let first = hevc_picture(idr, tools, 4, None, 50);
        assert_eq!(first.nal_unit_type, HEVC_NAL_IDR_W_RADL);
        assert_eq!(unsafe { first.pic_fields.bits }.coding_type(), HEVC_CODING_I);
        assert!(
            first
                .reference_frames
                .iter()
                .all(|picture| picture.flags == sys::VA_PICTURE_HEVC_INVALID)
        );
        let second = hevc_picture(p, tools, 5, Some(4), 50);
        assert_eq!(second.nal_unit_type, HEVC_NAL_TRAIL_R);
        assert_eq!(second.decoded_curr_pic.pic_order_cnt, 1);
        assert_eq!(second.reference_frames[0].picture_id, 4);
        assert_eq!(second.reference_frames[0].pic_order_cnt, 0);
        assert_eq!(
            second.reference_frames[0].flags,
            sys::VA_PICTURE_HEVC_RPS_ST_CURR_BEFORE
        );
        let bits = unsafe { second.pic_fields.bits };
        assert_eq!(bits.transform_skip_enabled_flag(), 1);
        assert_eq!(bits.cu_qp_delta_enabled_flag(), 1);
        assert_eq!(bits.pps_loop_filter_across_slices_enabled_flag(), 0);
    }

    #[test]
    fn an_hevc_slice_counts_the_coding_tree_units_of_the_coded_picture() {
        let (idr, p) = first_two_slots();
        let coding = coding(Codec::Hevc, Chroma::Yuv420);
        let first = hevc_slice(idr, coding, HevcTools::default(), None);
        assert_eq!(first.num_ctu_in_slice, 60 * 34);
        assert_eq!(first.slice_type, HEVC_SLICE_I);
        assert_eq!(unsafe { first.slice_fields.bits }.last_slice_of_pic_flag(), 1);
        let second = hevc_slice(p, coding, HevcTools::default(), Some(3));
        assert_eq!(second.slice_type, HEVC_SLICE_P);
        assert_eq!(second.ref_pic_list0[0].picture_id, 3);
        let big = HevcTools {
            log2_ctb: 6,
            ..HevcTools::default()
        };
        assert_eq!(hevc_slice(idr, coding, big, None).num_ctu_in_slice, 30 * 17);
    }

    #[test]
    fn rate_control_buffers_carry_the_average_the_one_second_window_and_a_one_frame_buffer() {
        let control = rate_control(rate());
        assert_eq!(control.bits_per_second, 20_000_000);
        assert_eq!(control.target_percentage, 100);
        assert_eq!(control.window_size, 1000);
        let buffer = hrd(rate());
        assert_eq!(buffer.buffer_size, 20_000_000 / 60);
        assert_eq!(buffer.initial_buffer_fullness, buffer.buffer_size);
        assert_eq!(frame_rate(60).framerate, 0x0001_003c);
    }

    #[test]
    fn a_packed_header_declares_its_length_in_bits_and_its_emulation_prevention() {
        let header = packed_header(sys::VAEncPackedHeaderType_VAEncPackedHeaderSequence, &[0; 10]);
        assert_eq!(header.bit_length, 80);
        assert_eq!(header.has_emulation_bytes, 1);
        assert_eq!(header.type_, 1);
    }
}
