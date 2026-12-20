use std::collections::BTreeMap;

use openremote_media::{
    Size,
    bitstream::{BitReader, skip_profile_tier_level},
};

use super::{
    rps::{self, ShortTermRps},
    scaling::ScalingLists,
    vui::skip_vui,
};
use crate::error::WindowsError;

const MAX_SUB_LAYERS_MINUS1: u32 = 6;
const MAX_SPS_ID: u32 = 15;
const MAX_PPS_ID: u32 = 63;
const MAX_DPB_SIZE: u32 = 16;
const MAX_SHORT_TERM_SETS: u32 = 64;
const MAX_LONG_TERM_CANDIDATES: u32 = 32;
const MAX_TILE_COLUMNS_MINUS1: u32 = 19;
const MAX_TILE_ROWS_MINUS1: u32 = 21;
const MAX_CHROMA_QP_OFFSETS_MINUS1: u32 = 5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Pcm {
    pub(crate) bit_depth_luma_minus1: u32,
    pub(crate) bit_depth_chroma_minus1: u32,
    pub(crate) log2_min_size_minus3: u32,
    pub(crate) log2_diff_max_min_size: u32,
    pub(crate) loop_filter_disabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LongTermCandidate {
    pub(crate) poc_lsb: u32,
    pub(crate) used: bool,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SpsRangeExtension {
    pub(crate) transform_skip_rotation: bool,
    pub(crate) transform_skip_context: bool,
    pub(crate) implicit_rdpcm: bool,
    pub(crate) explicit_rdpcm: bool,
    pub(crate) extended_precision_processing: bool,
    pub(crate) intra_smoothing_disabled: bool,
    pub(crate) high_precision_offsets: bool,
    pub(crate) persistent_rice_adaptation: bool,
    pub(crate) cabac_bypass_alignment: bool,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sps {
    pub(crate) id: u32,
    pub(crate) chroma_format_idc: u32,
    pub(crate) separate_colour_plane: bool,
    pub(crate) coded: Size,
    pub(crate) visible: Size,
    pub(crate) bit_depth_luma: u32,
    pub(crate) bit_depth_chroma: u32,
    pub(crate) log2_max_poc_lsb: u32,
    pub(crate) max_dec_pic_buffering: u32,
    pub(crate) log2_min_cb_size: u32,
    pub(crate) log2_diff_max_min_cb_size: u32,
    pub(crate) log2_min_tb_size: u32,
    pub(crate) log2_diff_max_min_tb_size: u32,
    pub(crate) max_transform_hierarchy_depth_inter: u32,
    pub(crate) max_transform_hierarchy_depth_intra: u32,
    pub(crate) scaling_lists: Option<ScalingLists>,
    pub(crate) amp: bool,
    pub(crate) sample_adaptive_offset: bool,
    pub(crate) pcm: Option<Pcm>,
    pub(crate) short_term_sets: Vec<ShortTermRps>,
    pub(crate) long_term_candidates: Option<Vec<LongTermCandidate>>,
    pub(crate) temporal_mvp: bool,
    pub(crate) strong_intra_smoothing: bool,
    pub(crate) range: SpsRangeExtension,
}

impl Sps {
    pub(crate) fn min_cb_size(&self) -> u32 {
        1 << self.log2_min_cb_size
    }

    pub(crate) fn pic_size_in_ctbs(&self) -> u32 {
        let ctb = 1 << (self.log2_min_cb_size + self.log2_diff_max_min_cb_size);
        self.coded.w.div_ceil(ctb) * self.coded.h.div_ceil(ctb)
    }

    pub(crate) fn pic_width_in_ctbs(&self) -> u32 {
        self.coded
            .w
            .div_ceil(1 << (self.log2_min_cb_size + self.log2_diff_max_min_cb_size))
    }

    pub(crate) fn pic_height_in_ctbs(&self) -> u32 {
        self.coded
            .h
            .div_ceil(1 << (self.log2_min_cb_size + self.log2_diff_max_min_cb_size))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tiles {
    pub(crate) columns_minus1: u32,
    pub(crate) rows_minus1: u32,
    pub(crate) uniform_spacing: bool,
    pub(crate) column_widths_minus1: Vec<u32>,
    pub(crate) row_heights_minus1: Vec<u32>,
    pub(crate) loop_filter_across: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Deblocking {
    pub(crate) override_enabled: bool,
    pub(crate) disabled: bool,
    pub(crate) beta_offset_div2: i32,
    pub(crate) tc_offset_div2: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ChromaQpOffsets {
    pub(crate) depth: u32,
    pub(crate) cb: Vec<i32>,
    pub(crate) cr: Vec<i32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PpsRangeExtension {
    pub(crate) log2_max_transform_skip_block_size_minus2: u32,
    pub(crate) cross_component_prediction: bool,
    pub(crate) chroma_qp_offsets: Option<ChromaQpOffsets>,
    pub(crate) log2_sao_offset_scale_luma: u32,
    pub(crate) log2_sao_offset_scale_chroma: u32,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pps {
    pub(crate) id: u32,
    pub(crate) sps_id: u32,
    pub(crate) dependent_slice_segments: bool,
    pub(crate) output_flag_present: bool,
    pub(crate) num_extra_slice_header_bits: u32,
    pub(crate) sign_data_hiding: bool,
    pub(crate) cabac_init_present: bool,
    pub(crate) num_ref_idx_l0_default_active_minus1: u32,
    pub(crate) num_ref_idx_l1_default_active_minus1: u32,
    pub(crate) init_qp_minus26: i32,
    pub(crate) constrained_intra_pred: bool,
    pub(crate) transform_skip: bool,
    pub(crate) cu_qp_delta_depth: Option<u32>,
    pub(crate) cb_qp_offset: i32,
    pub(crate) cr_qp_offset: i32,
    pub(crate) slice_chroma_qp_offsets_present: bool,
    pub(crate) weighted_pred: bool,
    pub(crate) weighted_bipred: bool,
    pub(crate) transquant_bypass: bool,
    pub(crate) entropy_coding_sync: bool,
    pub(crate) tiles: Option<Tiles>,
    pub(crate) loop_filter_across_slices: bool,
    pub(crate) deblocking: Deblocking,
    pub(crate) scaling_lists: Option<ScalingLists>,
    pub(crate) lists_modification_present: bool,
    pub(crate) log2_parallel_merge_level_minus2: u32,
    pub(crate) slice_segment_header_extension_present: bool,
    pub(crate) range: PpsRangeExtension,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ParameterSets {
    sps: BTreeMap<u32, Sps>,
    pps: BTreeMap<u32, Pps>,
}

impl ParameterSets {
    pub(crate) fn insert_sps(&mut self, nal: &[u8]) -> Result<(), WindowsError> {
        let sps = parse_sps(nal).ok_or(WindowsError::Bitstream)?;
        self.sps.insert(sps.id, sps);
        Ok(())
    }

    pub(crate) fn insert_pps(&mut self, nal: &[u8]) -> Result<(), WindowsError> {
        let pps = parse_pps(nal).ok_or(WindowsError::Bitstream)?;
        self.pps.insert(pps.id, pps);
        Ok(())
    }

    pub(crate) fn active(&self, pps_id: u32) -> Result<(&Sps, &Pps), WindowsError> {
        let pps = self.pps.get(&pps_id).ok_or(WindowsError::Bitstream)?;
        let sps = self.sps.get(&pps.sps_id).ok_or(WindowsError::Bitstream)?;
        Ok((sps, pps))
    }
}

fn at_most(value: u32, max: u32) -> Option<u32> {
    (value <= max).then_some(value)
}

fn parse_sps(nal: &[u8]) -> Option<Sps> {
    let mut bits = BitReader::new(nal.get(2..)?);
    bits.skip(4)?;
    let max_sub_layers_minus1 = at_most(bits.bits(3)?, MAX_SUB_LAYERS_MINUS1)?;
    bits.skip(1)?;
    skip_profile_tier_level(&mut bits, max_sub_layers_minus1)?;
    let id = at_most(bits.ue()?, MAX_SPS_ID)?;
    let chroma_format_idc = at_most(bits.ue()?, 3)?;
    let separate_colour_plane = chroma_format_idc == 3 && bits.flag()?;
    let coded = Size::new(bits.ue()?, bits.ue()?);
    let window = if bits.flag()? {
        [bits.ue()?, bits.ue()?, bits.ue()?, bits.ue()?]
    } else {
        [0; 4]
    };
    let visible = visible_size(coded, window, chroma_format_idc, separate_colour_plane)?;
    let bit_depth_luma = at_most(bits.ue()?, 8)? + 8;
    let bit_depth_chroma = at_most(bits.ue()?, 8)? + 8;
    let log2_max_poc_lsb = at_most(bits.ue()?, 12)? + 4;
    let ordering_info_present = bits.flag()?;
    let first_layer = if ordering_info_present {
        0
    } else {
        max_sub_layers_minus1
    };
    let mut max_dec_pic_buffering = 1;
    for _ in first_layer..=max_sub_layers_minus1 {
        max_dec_pic_buffering = at_most(bits.ue()?, MAX_DPB_SIZE - 1)? + 1;
        bits.ue()?;
        bits.ue()?;
    }
    let log2_min_cb_size = at_most(bits.ue()?, 3)? + 3;
    let log2_diff_max_min_cb_size = at_most(bits.ue()?, 6 - log2_min_cb_size)?;
    let log2_min_transform_block = at_most(bits.ue()?, 3)? + 2;
    let log2_transform_block_range = at_most(bits.ue()?, 3)?;
    let max_transform_hierarchy_depth_inter = at_most(bits.ue()?, 4)?;
    let max_transform_hierarchy_depth_intra = at_most(bits.ue()?, 4)?;
    let scaling_lists = if bits.flag()? {
        Some(if bits.flag()? {
            ScalingLists::parse(&mut bits)?
        } else {
            ScalingLists::default()
        })
    } else {
        None
    };
    let amp = bits.flag()?;
    let sample_adaptive_offset = bits.flag()?;
    let pcm = if bits.flag()? {
        Some(parse_pcm(&mut bits)?)
    } else {
        None
    };
    let short_term_count = at_most(bits.ue()?, MAX_SHORT_TERM_SETS)?;
    let mut short_term_sets = Vec::new();
    for _ in 0..short_term_count {
        let parsed = rps::parse(&mut bits, &short_term_sets, false)?;
        short_term_sets.push(parsed.rps);
    }
    let long_term_candidates = if bits.flag()? {
        Some(parse_long_term_candidates(&mut bits, log2_max_poc_lsb)?)
    } else {
        None
    };
    let temporal_mvp = bits.flag()?;
    let strong_intra_smoothing = bits.flag()?;
    if bits.flag()? {
        skip_vui(&mut bits, max_sub_layers_minus1)?;
    }
    let range = parse_sps_extensions(&mut bits)?;
    Some(Sps {
        id,
        chroma_format_idc,
        separate_colour_plane,
        coded,
        visible,
        bit_depth_luma,
        bit_depth_chroma,
        log2_max_poc_lsb,
        max_dec_pic_buffering,
        log2_min_cb_size,
        log2_diff_max_min_cb_size,
        log2_min_tb_size: log2_min_transform_block,
        log2_diff_max_min_tb_size: log2_transform_block_range,
        max_transform_hierarchy_depth_inter,
        max_transform_hierarchy_depth_intra,
        scaling_lists,
        amp,
        sample_adaptive_offset,
        pcm,
        short_term_sets,
        long_term_candidates,
        temporal_mvp,
        strong_intra_smoothing,
        range,
    })
}

fn visible_size(
    coded: Size,
    window: [u32; 4],
    chroma_format_idc: u32,
    separate_planes: bool,
) -> Option<Size> {
    let subsampled = !separate_planes && chroma_format_idc != 0;
    let unit_x = if subsampled && chroma_format_idc < 3 { 2 } else { 1 };
    let unit_y = if subsampled && chroma_format_idc == 1 {
        2
    } else {
        1
    };
    let [left, right, top, bottom] = window;
    let width = coded
        .w
        .checked_sub(left.checked_add(right)?.checked_mul(unit_x)?)?;
    let height = coded
        .h
        .checked_sub(top.checked_add(bottom)?.checked_mul(unit_y)?)?;
    (width > 0 && height > 0).then_some(Size::new(width, height))
}

fn parse_pcm(bits: &mut BitReader) -> Option<Pcm> {
    Some(Pcm {
        bit_depth_luma_minus1: bits.bits(4)?,
        bit_depth_chroma_minus1: bits.bits(4)?,
        log2_min_size_minus3: at_most(bits.ue()?, 2)?,
        log2_diff_max_min_size: at_most(bits.ue()?, 3)?,
        loop_filter_disabled: bits.flag()?,
    })
}

fn parse_long_term_candidates(bits: &mut BitReader, log2_max_poc_lsb: u32) -> Option<Vec<LongTermCandidate>> {
    let count = at_most(bits.ue()?, MAX_LONG_TERM_CANDIDATES)?;
    (0..count)
        .map(|_| {
            Some(LongTermCandidate {
                poc_lsb: bits.bits(log2_max_poc_lsb)?,
                used: bits.flag()?,
            })
        })
        .collect()
}

fn parse_sps_extensions(bits: &mut BitReader) -> Option<SpsRangeExtension> {
    if bits.bits_left() == 0 || !bits.flag()? {
        return Some(SpsRangeExtension::default());
    }
    let range = bits.flag()?;
    bits.skip(7)?;
    if !range {
        return Some(SpsRangeExtension::default());
    }
    Some(SpsRangeExtension {
        transform_skip_rotation: bits.flag()?,
        transform_skip_context: bits.flag()?,
        implicit_rdpcm: bits.flag()?,
        explicit_rdpcm: bits.flag()?,
        extended_precision_processing: bits.flag()?,
        intra_smoothing_disabled: bits.flag()?,
        high_precision_offsets: bits.flag()?,
        persistent_rice_adaptation: bits.flag()?,
        cabac_bypass_alignment: bits.flag()?,
    })
}

fn parse_pps(nal: &[u8]) -> Option<Pps> {
    let mut bits = BitReader::new(nal.get(2..)?);
    let id = at_most(bits.ue()?, MAX_PPS_ID)?;
    let sps_id = at_most(bits.ue()?, MAX_SPS_ID)?;
    let dependent_slice_segments = bits.flag()?;
    let output_flag_present = bits.flag()?;
    let num_extra_slice_header_bits = bits.bits(3)?;
    let sign_data_hiding = bits.flag()?;
    let cabac_init_present = bits.flag()?;
    let num_ref_idx_l0_default_active_minus1 = at_most(bits.ue()?, 14)?;
    let num_ref_idx_l1_default_active_minus1 = at_most(bits.ue()?, 14)?;
    let init_qp_minus26 = bits.se().filter(|qp| (-62..=25).contains(qp))?;
    let constrained_intra_pred = bits.flag()?;
    let transform_skip = bits.flag()?;
    let cu_qp_delta_depth = if bits.flag()? {
        Some(at_most(bits.ue()?, 6)?)
    } else {
        None
    };
    let cb_qp_offset = bits.se().filter(|offset| (-12..=12).contains(offset))?;
    let cr_qp_offset = bits.se().filter(|offset| (-12..=12).contains(offset))?;
    let slice_chroma_qp_offsets_present = bits.flag()?;
    let weighted_pred = bits.flag()?;
    let weighted_bipred = bits.flag()?;
    let transquant_bypass = bits.flag()?;
    let tiles_enabled = bits.flag()?;
    let entropy_coding_sync = bits.flag()?;
    let tiles = if tiles_enabled {
        Some(parse_tiles(&mut bits)?)
    } else {
        None
    };
    let loop_filter_across_slices = bits.flag()?;
    let deblocking = if bits.flag()? {
        parse_deblocking(&mut bits)?
    } else {
        Deblocking::default()
    };
    let scaling_lists = if bits.flag()? {
        Some(ScalingLists::parse(&mut bits)?)
    } else {
        None
    };
    let lists_modification_present = bits.flag()?;
    let log2_parallel_merge_level_minus2 = at_most(bits.ue()?, 4)?;
    let slice_segment_header_extension_present = bits.flag()?;
    let range = parse_pps_extensions(&mut bits, transform_skip)?;
    Some(Pps {
        id,
        sps_id,
        dependent_slice_segments,
        output_flag_present,
        num_extra_slice_header_bits,
        sign_data_hiding,
        cabac_init_present,
        num_ref_idx_l0_default_active_minus1,
        num_ref_idx_l1_default_active_minus1,
        init_qp_minus26,
        constrained_intra_pred,
        transform_skip,
        cu_qp_delta_depth,
        cb_qp_offset,
        cr_qp_offset,
        slice_chroma_qp_offsets_present,
        weighted_pred,
        weighted_bipred,
        transquant_bypass,
        entropy_coding_sync,
        tiles,
        loop_filter_across_slices,
        deblocking,
        scaling_lists,
        lists_modification_present,
        log2_parallel_merge_level_minus2,
        slice_segment_header_extension_present,
        range,
    })
}

fn parse_tiles(bits: &mut BitReader) -> Option<Tiles> {
    let columns_minus1 = at_most(bits.ue()?, MAX_TILE_COLUMNS_MINUS1)?;
    let rows_minus1 = at_most(bits.ue()?, MAX_TILE_ROWS_MINUS1)?;
    let uniform_spacing = bits.flag()?;
    let (column_widths_minus1, row_heights_minus1) = if uniform_spacing {
        (Vec::new(), Vec::new())
    } else {
        let columns = (0..columns_minus1)
            .map(|_| bits.ue())
            .collect::<Option<Vec<_>>>()?;
        let rows = (0..rows_minus1).map(|_| bits.ue()).collect::<Option<Vec<_>>>()?;
        (columns, rows)
    };
    Some(Tiles {
        columns_minus1,
        rows_minus1,
        uniform_spacing,
        column_widths_minus1,
        row_heights_minus1,
        loop_filter_across: bits.flag()?,
    })
}

fn parse_deblocking(bits: &mut BitReader) -> Option<Deblocking> {
    let override_enabled = bits.flag()?;
    let disabled = bits.flag()?;
    let (beta_offset_div2, tc_offset_div2) = if disabled {
        (0, 0)
    } else {
        let beta = bits.se().filter(|offset| (-6..=6).contains(offset))?;
        let tc = bits.se().filter(|offset| (-6..=6).contains(offset))?;
        (beta, tc)
    };
    Some(Deblocking {
        override_enabled,
        disabled,
        beta_offset_div2,
        tc_offset_div2,
    })
}

fn parse_pps_extensions(bits: &mut BitReader, transform_skip: bool) -> Option<PpsRangeExtension> {
    if bits.bits_left() == 0 || !bits.flag()? {
        return Some(PpsRangeExtension::default());
    }
    let range = bits.flag()?;
    bits.skip(7)?;
    if !range {
        return Some(PpsRangeExtension::default());
    }
    let log2_max_transform_skip_block_size_minus2 = if transform_skip {
        at_most(bits.ue()?, 3)?
    } else {
        0
    };
    let cross_component_prediction = bits.flag()?;
    let chroma_qp_offsets = if bits.flag()? {
        let depth = at_most(bits.ue()?, 6)?;
        let count = at_most(bits.ue()?, MAX_CHROMA_QP_OFFSETS_MINUS1)? + 1;
        let mut offsets = ChromaQpOffsets {
            depth,
            ..ChromaQpOffsets::default()
        };
        for _ in 0..count {
            offsets
                .cb
                .push(bits.se().filter(|offset| (-12..=12).contains(offset))?);
            offsets
                .cr
                .push(bits.se().filter(|offset| (-12..=12).contains(offset))?);
        }
        Some(offsets)
    } else {
        None
    };
    Some(PpsRangeExtension {
        log2_max_transform_skip_block_size_minus2,
        cross_component_prediction,
        chroma_qp_offsets,
        log2_sao_offset_scale_luma: at_most(bits.ue()?, 6)?,
        log2_sao_offset_scale_chroma: at_most(bits.ue()?, 6)?,
    })
}

#[cfg(test)]
mod tests {
    use openremote_media::{
        Chroma, Codec,
        bitstream::{RECORDED, nal_units},
    };

    use super::*;

    fn chroma_format_idc(chroma: Chroma) -> u32 {
        match chroma {
            Chroma::Yuv420 => 1,
            Chroma::Yuv422 => 2,
            Chroma::Yuv444 => 3,
        }
    }

    fn recorded_sets(annexb: &[u8]) -> ParameterSets {
        let mut sets = ParameterSets::default();
        for nal in nal_units(annexb) {
            match nal[0] >> 1 {
                33 => sets.insert_sps(nal).unwrap(),
                34 => sets.insert_pps(nal).unwrap(),
                _ => {}
            }
        }
        sets
    }

    #[test]
    fn recorded_sequences_report_their_format_and_size() {
        for keyframe in RECORDED.iter().filter(|frame| frame.codec == Codec::Hevc) {
            let sets = recorded_sets(keyframe.annexb);
            let (sps, pps) = sets.active(0).unwrap();
            let label = format!("{:?} {}", keyframe.chroma, keyframe.bit_depth);
            assert_eq!(
                sps.chroma_format_idc,
                chroma_format_idc(keyframe.chroma),
                "{label}"
            );
            assert_eq!(sps.bit_depth_luma, u32::from(keyframe.bit_depth), "{label}");
            assert_eq!(sps.bit_depth_chroma, u32::from(keyframe.bit_depth), "{label}");
            assert_eq!(sps.coded.w % sps.min_cb_size(), 0, "{label}");
            assert_eq!(sps.coded.h % sps.min_cb_size(), 0, "{label}");
            assert!(
                sps.visible.w <= sps.coded.w && sps.visible.h <= sps.coded.h,
                "{label}"
            );
            assert!(
                sps.pic_size_in_ctbs() >= sps.pic_width_in_ctbs() * sps.pic_height_in_ctbs(),
                "{label}"
            );
            assert!(sps.max_dec_pic_buffering >= 1, "{label}");
            assert_eq!(pps.sps_id, sps.id, "{label}");
        }
    }

    #[test]
    fn coding_tree_counts_round_up_partial_blocks() {
        let mut sps = recorded_sets(RECORDED[2].annexb).active(0).unwrap().0.clone();
        sps.coded = Size::new(1928, 1080);
        sps.log2_min_cb_size = 3;
        sps.log2_diff_max_min_cb_size = 3;
        assert_eq!((sps.pic_width_in_ctbs(), sps.pic_height_in_ctbs()), (31, 17));
        assert_eq!(sps.pic_size_in_ctbs(), 31 * 17);
        assert_eq!(sps.min_cb_size(), 8);
    }

    #[test]
    fn an_active_picture_set_needs_its_sequence_set() {
        let pps = nal_units(RECORDED[2].annexb)
            .find(|nal| nal[0] >> 1 == 34)
            .unwrap();
        let mut sets = ParameterSets::default();
        assert_eq!(sets.active(0).err(), Some(WindowsError::Bitstream));
        sets.insert_pps(pps).unwrap();
        assert_eq!(sets.active(0).err(), Some(WindowsError::Bitstream));
    }

    #[test]
    fn truncated_sequence_sets_are_bitstream_errors() {
        let sps = nal_units(RECORDED[2].annexb)
            .find(|nal| nal[0] >> 1 == 33)
            .unwrap();
        let mut sets = ParameterSets::default();
        assert_eq!(sets.insert_sps(&sps[..6]), Err(WindowsError::Bitstream));
    }
}
