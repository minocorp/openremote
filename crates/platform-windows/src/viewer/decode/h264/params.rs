use std::collections::BTreeMap;

use openremote_media::{Size, bitstream::BitReader};

use super::scaling::ScalingMatrix;
use crate::error::WindowsError;

const PROFILES_WITH_CHROMA_FORMAT: [u32; 13] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];
const MAX_SPS_ID: u32 = 31;
const MAX_PPS_ID: u32 = 255;
const MAX_REFERENCE_FRAMES: u32 = 16;
const MAX_CYCLE: u32 = 255;
const MACROBLOCK: u32 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PocType {
    Lsb {
        log2_max_lsb: u32,
    },
    Deltas {
        always_zero: bool,
        offset_for_non_ref_pic: i32,
        offset_for_top_to_bottom_field: i32,
        offsets_for_ref_frame: Vec<i32>,
    },
    Frames,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sps {
    pub(crate) id: u32,
    pub(crate) level_idc: u32,
    pub(crate) chroma_format_idc: u32,
    pub(crate) separate_colour_plane: bool,
    pub(crate) bit_depth_luma: u32,
    pub(crate) bit_depth_chroma: u32,
    pub(crate) scaling: Option<ScalingMatrix>,
    pub(crate) log2_max_frame_num: u32,
    pub(crate) poc: PocType,
    pub(crate) max_num_ref_frames: u32,
    pub(crate) width_in_mbs: u32,
    pub(crate) height_in_map_units: u32,
    pub(crate) frame_mbs_only: bool,
    pub(crate) direct_8x8_inference: bool,
    pub(crate) coded: Size,
    pub(crate) visible: Size,
}

impl Sps {
    pub(crate) fn max_frame_num(&self) -> u32 {
        1 << self.log2_max_frame_num
    }

    pub(crate) fn chroma_array_type(&self) -> u32 {
        if self.separate_colour_plane {
            0
        } else {
            self.chroma_format_idc
        }
    }
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pps {
    pub(crate) id: u32,
    pub(crate) sps_id: u32,
    pub(crate) entropy_coding_mode: bool,
    pub(crate) bottom_field_pic_order_in_frame_present: bool,
    pub(crate) num_ref_idx_l0_default_active_minus1: u32,
    pub(crate) num_ref_idx_l1_default_active_minus1: u32,
    pub(crate) weighted_pred: bool,
    pub(crate) weighted_bipred_idc: u32,
    pub(crate) pic_init_qp_minus26: i32,
    pub(crate) pic_init_qs_minus26: i32,
    pub(crate) chroma_qp_index_offset: i32,
    pub(crate) deblocking_filter_control_present: bool,
    pub(crate) constrained_intra_pred: bool,
    pub(crate) redundant_pic_cnt_present: bool,
    pub(crate) transform_8x8_mode: bool,
    pub(crate) scaling: ScalingMatrix,
    pub(crate) second_chroma_qp_index_offset: i32,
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
        let pps = parse_pps(nal, &self.sps)?;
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
    let mut bits = BitReader::new(nal.get(1..)?);
    let profile_idc = bits.bits(8)?;
    bits.skip(8)?;
    let level_idc = bits.bits(8)?;
    let id = at_most(bits.ue()?, MAX_SPS_ID)?;
    let mut chroma_format_idc = 1;
    let mut separate_colour_plane = false;
    let mut bit_depth_luma = 8;
    let mut bit_depth_chroma = 8;
    let mut scaling = None;
    if PROFILES_WITH_CHROMA_FORMAT.contains(&profile_idc) {
        chroma_format_idc = at_most(bits.ue()?, 3)?;
        separate_colour_plane = chroma_format_idc == 3 && bits.flag()?;
        bit_depth_luma = at_most(bits.ue()?, 6)? + 8;
        bit_depth_chroma = at_most(bits.ue()?, 6)? + 8;
        bits.skip(1)?;
        if bits.flag()? {
            let count = if chroma_format_idc == 3 { 12 } else { 8 };
            scaling = Some(ScalingMatrix::parse(&mut bits, count, None)?);
        }
    }
    let log2_max_frame_num = at_most(bits.ue()?, 12)? + 4;
    let poc = parse_poc_type(&mut bits)?;
    let max_num_ref_frames = at_most(bits.ue()?, MAX_REFERENCE_FRAMES)?;
    bits.skip(1)?;
    let width_in_mbs = bits.ue()?.checked_add(1)?;
    let height_in_map_units = bits.ue()?.checked_add(1)?;
    let frame_mbs_only = bits.flag()?;
    if !frame_mbs_only {
        bits.skip(1)?;
    }
    let direct_8x8_inference = bits.flag()?;
    let crop = if bits.flag()? {
        [bits.ue()?, bits.ue()?, bits.ue()?, bits.ue()?]
    } else {
        [0; 4]
    };
    let frame_height_in_mbs = height_in_map_units.checked_mul(if frame_mbs_only { 1 } else { 2 })?;
    let coded = Size::new(
        width_in_mbs.checked_mul(MACROBLOCK)?,
        frame_height_in_mbs.checked_mul(MACROBLOCK)?,
    );
    let chroma_array_type = if separate_colour_plane {
        0
    } else {
        chroma_format_idc
    };
    let visible = visible_size(coded, crop, chroma_array_type, frame_mbs_only)?;
    Some(Sps {
        id,
        level_idc,
        chroma_format_idc,
        separate_colour_plane,
        bit_depth_luma,
        bit_depth_chroma,
        scaling,
        log2_max_frame_num,
        poc,
        max_num_ref_frames,
        width_in_mbs,
        height_in_map_units,
        frame_mbs_only,
        direct_8x8_inference,
        coded,
        visible,
    })
}

fn parse_poc_type(bits: &mut BitReader) -> Option<PocType> {
    match bits.ue()? {
        0 => Some(PocType::Lsb {
            log2_max_lsb: at_most(bits.ue()?, 12)? + 4,
        }),
        1 => {
            let always_zero = bits.flag()?;
            let offset_for_non_ref_pic = bits.se()?;
            let offset_for_top_to_bottom_field = bits.se()?;
            let cycle = at_most(bits.ue()?, MAX_CYCLE)?;
            let offsets_for_ref_frame = (0..cycle).map(|_| bits.se()).collect::<Option<Vec<_>>>()?;
            Some(PocType::Deltas {
                always_zero,
                offset_for_non_ref_pic,
                offset_for_top_to_bottom_field,
                offsets_for_ref_frame,
            })
        }
        2 => Some(PocType::Frames),
        _ => None,
    }
}

fn visible_size(coded: Size, crop: [u32; 4], chroma_array_type: u32, frame_mbs_only: bool) -> Option<Size> {
    let unit_x = if matches!(chroma_array_type, 1 | 2) { 2 } else { 1 };
    let unit_y = (if chroma_array_type == 1 { 2 } else { 1 }) * if frame_mbs_only { 1 } else { 2 };
    let [left, right, top, bottom] = crop;
    let width = coded
        .w
        .checked_sub(left.checked_add(right)?.checked_mul(unit_x)?)?;
    let height = coded
        .h
        .checked_sub(top.checked_add(bottom)?.checked_mul(unit_y)?)?;
    (width > 0 && height > 0).then_some(Size::new(width, height))
}

fn parse_pps(nal: &[u8], sequences: &BTreeMap<u32, Sps>) -> Result<Pps, WindowsError> {
    let mut bits = BitReader::new(nal.get(1..).ok_or(WindowsError::Bitstream)?);
    let (id, sps_id) = read_ids(&mut bits).ok_or(WindowsError::Bitstream)?;
    let sps = sequences.get(&sps_id).ok_or(WindowsError::Bitstream)?;
    let entropy_coding_mode = bits.flag().ok_or(WindowsError::Bitstream)?;
    let bottom_field_pic_order_in_frame_present = bits.flag().ok_or(WindowsError::Bitstream)?;
    if bits.ue().ok_or(WindowsError::Bitstream)? != 0 {
        return Err(WindowsError::Unsupported("H.264 slice groups"));
    }
    let head = Head {
        id,
        entropy_coding_mode,
        bottom_field_pic_order_in_frame_present,
    };
    read_pps_body(&mut bits, sps, head).ok_or(WindowsError::Bitstream)
}

#[derive(Debug, Clone, Copy)]
struct Head {
    id: u32,
    entropy_coding_mode: bool,
    bottom_field_pic_order_in_frame_present: bool,
}

fn read_ids(bits: &mut BitReader) -> Option<(u32, u32)> {
    Some((at_most(bits.ue()?, MAX_PPS_ID)?, at_most(bits.ue()?, MAX_SPS_ID)?))
}

fn read_pps_body(bits: &mut BitReader, sps: &Sps, head: Head) -> Option<Pps> {
    let num_ref_idx_l0_default_active_minus1 = at_most(bits.ue()?, 31)?;
    let num_ref_idx_l1_default_active_minus1 = at_most(bits.ue()?, 31)?;
    let weighted_pred = bits.flag()?;
    let weighted_bipred_idc = at_most(bits.bits(2)?, 2)?;
    let slice_qp_base = bits.se().filter(|qp| (-26..=25).contains(qp))?;
    let switching_qp_base = bits.se().filter(|qs| (-26..=25).contains(qs))?;
    let chroma_qp_index_offset = bits.se().filter(|offset| (-12..=12).contains(offset))?;
    let deblocking_filter_control_present = bits.flag()?;
    let constrained_intra_pred = bits.flag()?;
    let redundant_pic_cnt_present = bits.flag()?;
    let sequence_scaling = sps.scaling.clone().unwrap_or_else(ScalingMatrix::flat);
    let (transform_8x8_mode, scaling, second_chroma_qp_index_offset) = if bits.more_rbsp_data() {
        let transform_8x8_mode = bits.flag()?;
        let scaling = if bits.flag()? {
            let chroma_lists = if sps.chroma_format_idc == 3 { 6 } else { 2 };
            let count = 6 + if transform_8x8_mode { chroma_lists } else { 0 };
            ScalingMatrix::parse(bits, count, sps.scaling.as_ref())?
        } else {
            sequence_scaling
        };
        let second = bits.se().filter(|offset| (-12..=12).contains(offset))?;
        (transform_8x8_mode, scaling, second)
    } else {
        (false, sequence_scaling, chroma_qp_index_offset)
    };
    Some(Pps {
        id: head.id,
        sps_id: sps.id,
        entropy_coding_mode: head.entropy_coding_mode,
        bottom_field_pic_order_in_frame_present: head.bottom_field_pic_order_in_frame_present,
        num_ref_idx_l0_default_active_minus1,
        num_ref_idx_l1_default_active_minus1,
        weighted_pred,
        weighted_bipred_idc,
        pic_init_qp_minus26: slice_qp_base,
        pic_init_qs_minus26: switching_qp_base,
        chroma_qp_index_offset,
        deblocking_filter_control_present,
        constrained_intra_pred,
        redundant_pic_cnt_present,
        transform_8x8_mode,
        scaling,
        second_chroma_qp_index_offset,
    })
}

#[cfg(test)]
mod tests {
    use openremote_media::{
        Codec,
        bitstream::{RECORDED, nal_units},
    };

    use super::*;
    use crate::viewer::decode::h264::build::{self, FULL_HD, PLAIN, PpsShape, SpsShape};

    fn sets(sps: SpsShape, pps: PpsShape) -> Result<ParameterSets, WindowsError> {
        let mut sets = ParameterSets::default();
        sets.insert_sps(&build::sps(sps))?;
        sets.insert_pps(&build::pps(pps))?;
        Ok(sets)
    }

    #[test]
    fn the_recorded_keyframe_describes_a_progressive_8bit_420_stream() {
        let keyframe = RECORDED.iter().find(|frame| frame.codec == Codec::H264).unwrap();
        let mut sets = ParameterSets::default();
        for nal in nal_units(keyframe.annexb) {
            match nal[0] & 0x1f {
                7 => sets.insert_sps(nal).unwrap(),
                8 => sets.insert_pps(nal).unwrap(),
                _ => {}
            }
        }
        let (sps, _) = sets.active(0).unwrap();
        assert_eq!(
            (sps.chroma_format_idc, sps.bit_depth_luma, sps.bit_depth_chroma),
            (1, 8, 8)
        );
        assert!(sps.frame_mbs_only);
        assert_eq!(sps.coded.w % 16, 0);
        assert_eq!(sps.coded.h % 16, 0);
        assert!(sps.visible.w <= sps.coded.w && sps.visible.h <= sps.coded.h);
    }

    #[test]
    fn cropping_trims_the_coded_size_to_the_visible_size() {
        let cases = [
            (FULL_HD, Size::new(1920, 1088), Size::new(1920, 1080)),
            (
                SpsShape {
                    width_in_mbs: 80,
                    height_in_mbs: 45,
                    crop_bottom: 0,
                    ..FULL_HD
                },
                Size::new(1280, 720),
                Size::new(1280, 720),
            ),
            (
                SpsShape {
                    chroma_format_idc: 3,
                    ..FULL_HD
                },
                Size::new(1920, 1088),
                Size::new(1920, 1084),
            ),
        ];
        for (shape, coded, visible) in cases {
            let sets = sets(shape, PLAIN).unwrap();
            let (sps, _) = sets.active(0).unwrap();
            assert_eq!((sps.coded, sps.visible), (coded, visible), "{shape:?}");
        }
    }

    #[test]
    fn sequence_fields_are_read_from_the_bitstream() {
        let sets = sets(FULL_HD, PLAIN).unwrap();
        let (sps, pps) = sets.active(0).unwrap();
        assert_eq!(sps.level_idc, 40);
        assert_eq!(sps.max_frame_num(), 16);
        assert_eq!(sps.poc, PocType::Lsb { log2_max_lsb: 6 });
        assert_eq!(sps.max_num_ref_frames, 2);
        assert_eq!(sps.chroma_array_type(), 1);
        assert!(pps.entropy_coding_mode && pps.deblocking_filter_control_present);
        assert!(!pps.transform_8x8_mode);
        assert_eq!(pps.scaling, ScalingMatrix::flat());
        assert_eq!(pps.second_chroma_qp_index_offset, pps.chroma_qp_index_offset);
    }

    #[test]
    fn slice_groups_are_unsupported() {
        let shape = PpsShape {
            slice_groups_minus1: 1,
            ..PLAIN
        };
        assert_eq!(
            sets(FULL_HD, shape),
            Err(WindowsError::Unsupported("H.264 slice groups"))
        );
    }

    #[test]
    fn picture_sets_need_their_sequence_set_first() {
        let mut sets = ParameterSets::default();
        assert_eq!(sets.insert_pps(&build::pps(PLAIN)), Err(WindowsError::Bitstream));
        assert_eq!(sets.active(0).err(), Some(WindowsError::Bitstream));
    }

    #[test]
    fn truncated_sequence_sets_are_bitstream_errors() {
        let mut sets = ParameterSets::default();
        let sps = build::sps(FULL_HD);
        assert_eq!(sets.insert_sps(&sps[..4]), Err(WindowsError::Bitstream));
    }
}
