use super::{
    dpb::{Reference, ReferenceSets},
    params::{Pps, Sps},
    scaling::ScalingLists,
    slice::{NalHeader, PictureHeader},
};
use crate::viewer::decode::dxva::{BitFields, UNUSED_ENTRY, picture_entry};

const REFERENCE_LIST: usize = 15;
const SET_ENTRIES: usize = 8;
const TILE_COLUMNS: usize = 19;
const TILE_ROWS: usize = 21;
const CHROMA_QP_OFFSETS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C, packed)]
pub(crate) struct HevcPictureParameters {
    pub(crate) pic_width_in_min_cbs_y: u16,
    pub(crate) pic_height_in_min_cbs_y: u16,
    pub(crate) format_and_sequence_info_flags: u16,
    pub(crate) curr_pic: u8,
    pub(crate) sps_max_dec_pic_buffering_minus1: u8,
    pub(crate) log2_min_luma_coding_block_size_minus3: u8,
    pub(crate) log2_diff_max_min_luma_coding_block_size: u8,
    pub(crate) log2_min_transform_block_size_minus2: u8,
    pub(crate) log2_diff_max_min_transform_block_size: u8,
    pub(crate) max_transform_hierarchy_depth_inter: u8,
    pub(crate) max_transform_hierarchy_depth_intra: u8,
    pub(crate) num_short_term_ref_pic_sets: u8,
    pub(crate) num_long_term_ref_pics_sps: u8,
    pub(crate) num_ref_idx_l0_default_active_minus1: u8,
    pub(crate) num_ref_idx_l1_default_active_minus1: u8,
    pub(crate) init_qp_minus26: i8,
    pub(crate) num_delta_pocs_of_ref_rps_idx: u8,
    pub(crate) num_bits_for_short_term_rps_in_slice: u16,
    pub(crate) reserved_bits2: u16,
    pub(crate) coding_param_tool_flags: u32,
    pub(crate) coding_setting_picture_property_flags: u32,
    pub(crate) pps_cb_qp_offset: i8,
    pub(crate) pps_cr_qp_offset: i8,
    pub(crate) num_tile_columns_minus1: u8,
    pub(crate) num_tile_rows_minus1: u8,
    pub(crate) column_width_minus1: [u16; TILE_COLUMNS],
    pub(crate) row_height_minus1: [u16; TILE_ROWS],
    pub(crate) diff_cu_qp_delta_depth: u8,
    pub(crate) pps_beta_offset_div2: i8,
    pub(crate) pps_tc_offset_div2: i8,
    pub(crate) log2_parallel_merge_level_minus2: u8,
    pub(crate) curr_pic_order_cnt_val: i32,
    pub(crate) ref_pic_list: [u8; REFERENCE_LIST],
    pub(crate) reserved_bits5: u8,
    pub(crate) pic_order_cnt_val_list: [i32; REFERENCE_LIST],
    pub(crate) ref_pic_set_st_curr_before: [u8; SET_ENTRIES],
    pub(crate) ref_pic_set_st_curr_after: [u8; SET_ENTRIES],
    pub(crate) ref_pic_set_lt_curr: [u8; SET_ENTRIES],
    pub(crate) reserved_bits6: u16,
    pub(crate) reserved_bits7: u16,
    pub(crate) status_report_feedback_number: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C, packed)]
pub(crate) struct HevcRangeExtensionParameters {
    pub(crate) params: HevcPictureParameters,
    pub(crate) range_extension_flags: u16,
    pub(crate) diff_cu_chroma_qp_offset_depth: u8,
    pub(crate) log2_sao_offset_scale_luma: u8,
    pub(crate) log2_sao_offset_scale_chroma: u8,
    pub(crate) log2_max_transform_skip_block_size_minus2: u8,
    pub(crate) cb_qp_offset_list: [i8; CHROMA_QP_OFFSETS],
    pub(crate) cr_qp_offset_list: [i8; CHROMA_QP_OFFSETS],
    pub(crate) chroma_qp_offset_list_len_minus1: u8,
    pub(crate) reserved_bits9: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C, packed)]
pub(crate) struct HevcQuantizationMatrix {
    pub(crate) lists4x4: [[u8; 16]; 6],
    pub(crate) lists8x8: [[u8; 64]; 6],
    pub(crate) lists16x16: [[u8; 64]; 6],
    pub(crate) lists32x32: [[u8; 64]; 2],
    pub(crate) dc16x16: [u8; 6],
    pub(crate) dc32x32: [u8; 2],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Picture<'a> {
    pub(crate) sps: &'a Sps,
    pub(crate) pps: &'a Pps,
    pub(crate) nal: NalHeader,
    pub(crate) header: &'a PictureHeader,
    pub(crate) intra: bool,
    pub(crate) poc: i32,
    pub(crate) target: usize,
    pub(crate) references: &'a [Reference],
    pub(crate) sets: &'a ReferenceSets,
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

fn count(values: usize) -> u8 {
    u8::try_from(values).unwrap_or(u8::MAX)
}

pub(crate) fn picture_parameters(picture: &Picture<'_>) -> HevcPictureParameters {
    let Picture { sps, pps, .. } = *picture;
    let (ref_pic_list, pic_order_cnt_val_list) = reference_list(picture.references);
    let index_of = |slots: &[usize]| set_indices(picture.references, slots);
    let (columns, rows) = tile_sizes(sps, pps);
    HevcPictureParameters {
        pic_width_in_min_cbs_y: half(sps.coded.w / sps.min_cb_size()),
        pic_height_in_min_cbs_y: half(sps.coded.h / sps.min_cb_size()),
        format_and_sequence_info_flags: BitFields::default()
            .field(sps.chroma_format_idc, 2)
            .flag(sps.separate_colour_plane)
            .field(sps.bit_depth_luma - 8, 3)
            .field(sps.bit_depth_chroma - 8, 3)
            .field(sps.log2_max_poc_lsb - 4, 4)
            .half_word(),
        curr_pic: picture_entry(picture.target, false),
        sps_max_dec_pic_buffering_minus1: byte(sps.max_dec_pic_buffering - 1),
        log2_min_luma_coding_block_size_minus3: byte(sps.log2_min_cb_size - 3),
        log2_diff_max_min_luma_coding_block_size: byte(sps.log2_diff_max_min_cb_size),
        log2_min_transform_block_size_minus2: byte(sps.log2_min_tb_size - 2),
        log2_diff_max_min_transform_block_size: byte(sps.log2_diff_max_min_tb_size),
        max_transform_hierarchy_depth_inter: byte(sps.max_transform_hierarchy_depth_inter),
        max_transform_hierarchy_depth_intra: byte(sps.max_transform_hierarchy_depth_intra),
        num_short_term_ref_pic_sets: count(sps.short_term_sets.len()),
        num_long_term_ref_pics_sps: count(sps.long_term_candidates.as_ref().map_or(0, Vec::len)),
        num_ref_idx_l0_default_active_minus1: byte(pps.num_ref_idx_l0_default_active_minus1),
        num_ref_idx_l1_default_active_minus1: byte(pps.num_ref_idx_l1_default_active_minus1),
        init_qp_minus26: signed(pps.init_qp_minus26),
        num_delta_pocs_of_ref_rps_idx: byte(picture.header.reference_deltas),
        num_bits_for_short_term_rps_in_slice: half(picture.header.short_term_bits),
        reserved_bits2: 0,
        coding_param_tool_flags: tool_flags(sps, pps),
        coding_setting_picture_property_flags: property_flags(picture),
        pps_cb_qp_offset: signed(pps.cb_qp_offset),
        pps_cr_qp_offset: signed(pps.cr_qp_offset),
        num_tile_columns_minus1: byte(pps.tiles.as_ref().map_or(0, |tiles| tiles.columns_minus1)),
        num_tile_rows_minus1: byte(pps.tiles.as_ref().map_or(0, |tiles| tiles.rows_minus1)),
        column_width_minus1: columns,
        row_height_minus1: rows,
        diff_cu_qp_delta_depth: byte(pps.cu_qp_delta_depth.unwrap_or(0)),
        pps_beta_offset_div2: signed(pps.deblocking.beta_offset_div2),
        pps_tc_offset_div2: signed(pps.deblocking.tc_offset_div2),
        log2_parallel_merge_level_minus2: byte(pps.log2_parallel_merge_level_minus2),
        curr_pic_order_cnt_val: picture.poc,
        ref_pic_list,
        reserved_bits5: 0,
        pic_order_cnt_val_list,
        ref_pic_set_st_curr_before: index_of(&picture.sets.before),
        ref_pic_set_st_curr_after: index_of(&picture.sets.after),
        ref_pic_set_lt_curr: index_of(&picture.sets.long_term),
        reserved_bits6: 0,
        reserved_bits7: 0,
        status_report_feedback_number: picture.feedback,
    }
}

fn tool_flags(sps: &Sps, pps: &Pps) -> u32 {
    let pcm = sps.pcm.unwrap_or_default();
    BitFields::default()
        .flag(sps.scaling_lists.is_some())
        .flag(sps.amp)
        .flag(sps.sample_adaptive_offset)
        .flag(sps.pcm.is_some())
        .field(pcm.bit_depth_luma_minus1, 4)
        .field(pcm.bit_depth_chroma_minus1, 4)
        .field(pcm.log2_min_size_minus3, 2)
        .field(pcm.log2_diff_max_min_size, 2)
        .flag(pcm.loop_filter_disabled)
        .flag(sps.long_term_candidates.is_some())
        .flag(sps.temporal_mvp)
        .flag(sps.strong_intra_smoothing)
        .flag(pps.dependent_slice_segments)
        .flag(pps.output_flag_present)
        .field(pps.num_extra_slice_header_bits, 3)
        .flag(pps.sign_data_hiding)
        .flag(pps.cabac_init_present)
        .word()
}

fn property_flags(picture: &Picture<'_>) -> u32 {
    let pps = picture.pps;
    let tiles = pps.tiles.as_ref();
    BitFields::default()
        .flag(pps.constrained_intra_pred)
        .flag(pps.transform_skip)
        .flag(pps.cu_qp_delta_depth.is_some())
        .flag(pps.slice_chroma_qp_offsets_present)
        .flag(pps.weighted_pred)
        .flag(pps.weighted_bipred)
        .flag(pps.transquant_bypass)
        .flag(tiles.is_some())
        .flag(pps.entropy_coding_sync)
        .flag(tiles.is_some_and(|tiles| tiles.uniform_spacing))
        .flag(tiles.is_some_and(|tiles| tiles.loop_filter_across))
        .flag(pps.loop_filter_across_slices)
        .flag(pps.deblocking.override_enabled)
        .flag(pps.deblocking.disabled)
        .flag(pps.lists_modification_present)
        .flag(pps.slice_segment_header_extension_present)
        .flag(picture.nal.is_irap())
        .flag(picture.nal.is_idr())
        .flag(picture.intra)
        .word()
}

fn tile_sizes(sps: &Sps, pps: &Pps) -> ([u16; TILE_COLUMNS], [u16; TILE_ROWS]) {
    let mut columns = [0; TILE_COLUMNS];
    let mut rows = [0; TILE_ROWS];
    if let Some(tiles) = pps.tiles.as_ref().filter(|tiles| !tiles.uniform_spacing) {
        fill_tiles(&mut columns, &tiles.column_widths_minus1, sps.pic_width_in_ctbs());
        fill_tiles(&mut rows, &tiles.row_heights_minus1, sps.pic_height_in_ctbs());
    }
    (columns, rows)
}

fn fill_tiles(out: &mut [u16], coded_minus1: &[u32], total: u32) {
    let used: u32 = coded_minus1.iter().map(|size| size + 1).sum();
    let last = total.saturating_sub(used).saturating_sub(1);
    for (slot, size) in out.iter_mut().zip(coded_minus1.iter().copied().chain([last])) {
        *slot = half(size);
    }
}

fn reference_list(references: &[Reference]) -> ([u8; REFERENCE_LIST], [i32; REFERENCE_LIST]) {
    let mut entries = [UNUSED_ENTRY; REFERENCE_LIST];
    let mut counts = [0; REFERENCE_LIST];
    for ((entry, count), reference) in entries.iter_mut().zip(counts.iter_mut()).zip(references) {
        *entry = picture_entry(reference.slot, reference.long_term);
        *count = reference.poc;
    }
    (entries, counts)
}

fn set_indices(references: &[Reference], slots: &[usize]) -> [u8; SET_ENTRIES] {
    let mut indices = [UNUSED_ENTRY; SET_ENTRIES];
    for (index, slot) in indices.iter_mut().zip(slots) {
        if let Some(position) = references.iter().position(|reference| reference.slot == *slot) {
            *index = count(position);
        }
    }
    indices
}

pub(crate) fn range_extension(
    params: HevcPictureParameters,
    sps: &Sps,
    pps: &Pps,
) -> HevcRangeExtensionParameters {
    let offsets = pps.range.chroma_qp_offsets.as_ref();
    let list = |values: Option<&Vec<i32>>| {
        let mut out = [0; CHROMA_QP_OFFSETS];
        for (slot, value) in out.iter_mut().zip(values.into_iter().flatten()) {
            *slot = signed(*value);
        }
        out
    };
    HevcRangeExtensionParameters {
        params,
        range_extension_flags: BitFields::default()
            .flag(sps.range.transform_skip_rotation)
            .flag(sps.range.transform_skip_context)
            .flag(sps.range.implicit_rdpcm)
            .flag(sps.range.explicit_rdpcm)
            .flag(sps.range.extended_precision_processing)
            .flag(sps.range.intra_smoothing_disabled)
            .flag(sps.range.persistent_rice_adaptation)
            .flag(sps.range.high_precision_offsets)
            .flag(sps.range.cabac_bypass_alignment)
            .flag(pps.range.cross_component_prediction)
            .flag(offsets.is_some())
            .half_word(),
        diff_cu_chroma_qp_offset_depth: byte(offsets.map_or(0, |offsets| offsets.depth)),
        log2_sao_offset_scale_luma: byte(pps.range.log2_sao_offset_scale_luma),
        log2_sao_offset_scale_chroma: byte(pps.range.log2_sao_offset_scale_chroma),
        log2_max_transform_skip_block_size_minus2: byte(pps.range.log2_max_transform_skip_block_size_minus2),
        cb_qp_offset_list: list(offsets.map(|offsets| &offsets.cb)),
        cr_qp_offset_list: list(offsets.map(|offsets| &offsets.cr)),
        chroma_qp_offset_list_len_minus1: count(
            offsets.map_or(1, |offsets| offsets.cb.len()).saturating_sub(1),
        ),
        reserved_bits9: 0,
    }
}

pub(crate) fn quantization_matrix(lists: &ScalingLists) -> HevcQuantizationMatrix {
    let mut matrix = HevcQuantizationMatrix {
        lists4x4: [[0; 16]; 6],
        lists8x8: lists.lists[1],
        lists16x16: lists.lists[2],
        lists32x32: [lists.lists[3][0], lists.lists[3][3]],
        dc16x16: lists.dc[0],
        dc32x32: [lists.dc[1][0], lists.dc[1][3]],
    };
    for (out, list) in matrix.lists4x4.iter_mut().zip(&lists.lists[0]) {
        out.copy_from_slice(&list[..16]);
    }
    matrix
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;

    #[test]
    fn structures_match_the_packed_dxva_layouts() {
        assert_eq!(size_of::<HevcPictureParameters>(), 232);
        assert_eq!(size_of::<HevcRangeExtensionParameters>(), 253);
        assert_eq!(size_of::<HevcQuantizationMatrix>(), 1000);
        let offsets = [
            (offset_of!(HevcPictureParameters, curr_pic), 6),
            (
                offset_of!(HevcPictureParameters, num_bits_for_short_term_rps_in_slice),
                20,
            ),
            (offset_of!(HevcPictureParameters, coding_param_tool_flags), 24),
            (offset_of!(HevcPictureParameters, column_width_minus1), 36),
            (offset_of!(HevcPictureParameters, row_height_minus1), 74),
            (offset_of!(HevcPictureParameters, curr_pic_order_cnt_val), 120),
            (offset_of!(HevcPictureParameters, ref_pic_list), 124),
            (offset_of!(HevcPictureParameters, pic_order_cnt_val_list), 140),
            (offset_of!(HevcPictureParameters, ref_pic_set_st_curr_before), 200),
            (
                offset_of!(HevcPictureParameters, status_report_feedback_number),
                228,
            ),
            (
                offset_of!(HevcRangeExtensionParameters, range_extension_flags),
                232,
            ),
            (offset_of!(HevcRangeExtensionParameters, cb_qp_offset_list), 238),
            (
                offset_of!(HevcRangeExtensionParameters, chroma_qp_offset_list_len_minus1),
                250,
            ),
            (offset_of!(HevcQuantizationMatrix, dc16x16), 992),
        ];
        for (actual, expected) in offsets {
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn non_uniform_tiles_list_every_column_including_the_derived_last_one() {
        let mut out = [0_u16; 4];
        fill_tiles(&mut out, &[2, 4], 15);
        assert_eq!(out, [2, 4, 6, 0]);
    }

    #[test]
    fn reference_sets_index_into_the_reference_list() {
        let references = [
            Reference {
                poc: 4,
                slot: 3,
                long_term: false,
            },
            Reference {
                poc: 0,
                slot: 1,
                long_term: true,
            },
        ];
        let (entries, counts) = reference_list(&references);
        assert_eq!(entries[..3], [3, 0x81, UNUSED_ENTRY]);
        assert_eq!(counts[..3], [4, 0, 0]);
        let indices = set_indices(&references, &[1, 3]);
        assert_eq!(indices[..3], [1, 0, UNUSED_ENTRY]);
    }

    #[test]
    fn the_quantization_matrix_keeps_the_luma_and_chroma_32x32_lists() {
        let mut lists = ScalingLists::default();
        lists.lists[0][2][..16].copy_from_slice(&[7; 16]);
        lists.lists[3][3] = [9; 64];
        lists.dc[1][3] = 11;
        let matrix = quantization_matrix(&lists);
        assert_eq!(matrix.lists4x4[2], [7; 16]);
        assert_eq!(matrix.lists32x32[1], [9; 64]);
        assert_eq!(matrix.dc32x32, [16, 11]);
        assert_eq!(matrix.lists8x8[0], lists.lists[1][0]);
    }
}
