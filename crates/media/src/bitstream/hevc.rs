use std::ops::BitOr;

use super::{
    chroma::chroma_format_idc,
    sequence::{Sequence, crop, push_parameter_set, write_crop, write_vui_signal},
    writer::BitWriter,
};
use crate::types::{Chroma, Size};

const VPS: u8 = 32;
const SPS: u8 = 33;
const PPS: u8 = 34;
const TEMPORAL_ID_PLUS1: u8 = 1;
const MAIN: u32 = 1;
const MAIN_10: u32 = 2;
const RANGE_EXTENSIONS: u32 = 4;
const MAIN_444_CONSTRAINTS: u32 = 0b1_1100_0001;
const RANGE_CONSTRAINT_BITS: u32 = 9;
const GENERAL_RESERVED_BITS: u32 = 43;
const SPS_EXTENSION_UNUSED_BITS: u32 = 7;
const VPS_RESERVED: u32 = 0xffff;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcLayout {
    pub min_cu_log2: u8,
    pub max_cu_log2: u8,
    pub min_tu_log2: u8,
    pub max_tu_log2: u8,
    pub depth_inter: u8,
    pub depth_intra: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HevcTools(u32);

impl HevcTools {
    pub const AMP: Self = Self(1);
    pub const SAO: Self = Self(1 << 1);
    pub const TRANSFORM_SKIP: Self = Self(1 << 2);
    pub const LONG_TERM: Self = Self(1 << 3);
    pub const TRANSFORM_SKIP_ROTATION: Self = Self(1 << 4);
    pub const TRANSFORM_SKIP_CONTEXT: Self = Self(1 << 5);
    pub const IMPLICIT_RDPCM: Self = Self(1 << 6);
    pub const EXPLICIT_RDPCM: Self = Self(1 << 7);
    pub const EXTENDED_PRECISION: Self = Self(1 << 8);
    pub const INTRA_SMOOTHING_DISABLED: Self = Self(1 << 9);
    pub const HIGH_PRECISION_OFFSETS: Self = Self(1 << 10);
    pub const PERSISTENT_RICE_ADAPTATION: Self = Self(1 << 11);
    pub const CABAC_BYPASS_ALIGNMENT: Self = Self(1 << 12);
    pub const CU_QP_DELTA: Self = Self(1 << 13);
    pub const CABAC_INIT: Self = Self(1 << 14);
    pub const SLICE_CHROMA_QP_OFFSETS: Self = Self(1 << 15);
    pub const LOOP_FILTER_ACROSS_SLICES: Self = Self(1 << 16);
    pub const DEBLOCKING_CONTROL: Self = Self(1 << 17);
    const RANGE_EXTENSION: [Self; 9] = [
        Self::TRANSFORM_SKIP_ROTATION,
        Self::TRANSFORM_SKIP_CONTEXT,
        Self::IMPLICIT_RDPCM,
        Self::EXPLICIT_RDPCM,
        Self::EXTENDED_PRECISION,
        Self::INTRA_SMOOTHING_DISABLED,
        Self::HIGH_PRECISION_OFFSETS,
        Self::PERSISTENT_RICE_ADAPTATION,
        Self::CABAC_BYPASS_ALIGNMENT,
    ];

    pub const fn contains(self, tools: Self) -> bool {
        self.0 & tools.0 == tools.0
    }

    fn has_range_extension(self) -> bool {
        Self::RANGE_EXTENSION.iter().any(|tool| self.contains(*tool))
    }
}

impl BitOr for HevcTools {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HevcCoding {
    pub coded: Size,
    pub high_tier: bool,
    pub layout: HevcLayout,
    pub tools: HevcTools,
    pub log2_max_poc_lsb: u8,
}

pub fn hevc_parameter_sets(sequence: &Sequence, coding: &HevcCoding) -> Vec<u8> {
    let mut stream = Vec::new();
    push_parameter_set(&mut stream, &header(VPS), &vps(sequence, coding));
    push_parameter_set(&mut stream, &header(SPS), &sps(sequence, coding));
    push_parameter_set(&mut stream, &header(PPS), &pps(coding.tools));
    stream
}

const fn header(nal_type: u8) -> [u8; 2] {
    [nal_type << 1, TEMPORAL_ID_PLUS1]
}

fn vps(sequence: &Sequence, coding: &HevcCoding) -> Vec<u8> {
    let mut bits = BitWriter::default();
    bits.bits(0, 4);
    bits.flag(true);
    bits.flag(true);
    bits.bits(0, 6);
    bits.bits(0, 3);
    bits.flag(true);
    bits.bits(VPS_RESERVED, 16);
    profile_tier_level(&mut bits, sequence, coding);
    bits.flag(false);
    decoded_picture_buffer(&mut bits, sequence.references);
    bits.bits(0, 6);
    bits.ue(0);
    bits.flag(false);
    bits.flag(false);
    bits.trailing_bits();
    bits.into_rbsp()
}

fn sps(sequence: &Sequence, coding: &HevcCoding) -> Vec<u8> {
    let layout = coding.layout;
    let tools = coding.tools;
    let mut bits = BitWriter::default();
    bits.bits(0, 4);
    bits.bits(0, 3);
    bits.flag(true);
    profile_tier_level(&mut bits, sequence, coding);
    bits.ue(0);
    let chroma_format = chroma_format_idc(sequence.chroma);
    bits.ue(chroma_format);
    if chroma_format == 3 {
        bits.flag(false);
    }
    bits.ue(coding.coded.w);
    bits.ue(coding.coded.h);
    write_crop(&mut bits, crop(sequence.chroma, sequence.size, coding.coded));
    bits.ue(0);
    bits.ue(0);
    bits.ue(u32::from(coding.log2_max_poc_lsb.saturating_sub(4)));
    bits.flag(false);
    decoded_picture_buffer(&mut bits, sequence.references);
    bits.ue(u32::from(layout.min_cu_log2.saturating_sub(3)));
    bits.ue(u32::from(layout.max_cu_log2.saturating_sub(layout.min_cu_log2)));
    bits.ue(u32::from(layout.min_tu_log2.saturating_sub(2)));
    bits.ue(u32::from(layout.max_tu_log2.saturating_sub(layout.min_tu_log2)));
    bits.ue(u32::from(layout.depth_inter));
    bits.ue(u32::from(layout.depth_intra));
    bits.flag(false);
    bits.flag(tools.contains(HevcTools::AMP));
    bits.flag(tools.contains(HevcTools::SAO));
    bits.flag(false);
    bits.ue(0);
    bits.flag(tools.contains(HevcTools::LONG_TERM));
    if tools.contains(HevcTools::LONG_TERM) {
        bits.ue(0);
    }
    bits.flag(false);
    bits.flag(false);
    bits.flag(true);
    vui(&mut bits, sequence);
    let range_extension = tools.has_range_extension();
    bits.flag(range_extension);
    if range_extension {
        bits.flag(true);
        bits.bits(0, SPS_EXTENSION_UNUSED_BITS);
        for tool in HevcTools::RANGE_EXTENSION {
            bits.flag(tools.contains(tool));
        }
    }
    bits.trailing_bits();
    bits.into_rbsp()
}

fn pps(tools: HevcTools) -> Vec<u8> {
    let mut bits = BitWriter::default();
    bits.ue(0);
    bits.ue(0);
    bits.flag(false);
    bits.flag(false);
    bits.bits(0, 3);
    bits.flag(false);
    bits.flag(tools.contains(HevcTools::CABAC_INIT));
    bits.ue(0);
    bits.ue(0);
    bits.se(0);
    bits.flag(false);
    bits.flag(tools.contains(HevcTools::TRANSFORM_SKIP));
    bits.flag(tools.contains(HevcTools::CU_QP_DELTA));
    if tools.contains(HevcTools::CU_QP_DELTA) {
        bits.ue(0);
    }
    bits.se(0);
    bits.se(0);
    bits.flag(tools.contains(HevcTools::SLICE_CHROMA_QP_OFFSETS));
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
    bits.flag(tools.contains(HevcTools::LOOP_FILTER_ACROSS_SLICES));
    bits.flag(tools.contains(HevcTools::DEBLOCKING_CONTROL));
    if tools.contains(HevcTools::DEBLOCKING_CONTROL) {
        bits.flag(false);
        bits.flag(false);
        bits.se(0);
        bits.se(0);
    }
    bits.flag(false);
    bits.flag(false);
    bits.ue(0);
    bits.flag(false);
    bits.flag(false);
    bits.trailing_bits();
    bits.into_rbsp()
}

fn profile_tier_level(bits: &mut BitWriter, sequence: &Sequence, coding: &HevcCoding) {
    let profile = profile(sequence.chroma);
    bits.bits(0, 2);
    bits.flag(coding.high_tier);
    bits.bits(profile, 5);
    bits.bits(compatibility_flags(profile), 32);
    bits.flag(true);
    bits.flag(false);
    bits.flag(true);
    bits.flag(true);
    if profile == RANGE_EXTENSIONS {
        bits.bits(MAIN_444_CONSTRAINTS, RANGE_CONSTRAINT_BITS);
        bits.bits(0, GENERAL_RESERVED_BITS - RANGE_CONSTRAINT_BITS);
    } else {
        bits.bits(0, GENERAL_RESERVED_BITS);
    }
    bits.flag(false);
    bits.bits(u32::from(sequence.level_idc), 8);
}

fn decoded_picture_buffer(bits: &mut BitWriter, references: u8) {
    bits.ue(u32::from(references));
    bits.ue(0);
    bits.ue(0);
}

fn vui(bits: &mut BitWriter, sequence: &Sequence) {
    write_vui_signal(bits, sequence);
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
}

const fn profile(chroma: Chroma) -> u32 {
    match chroma {
        Chroma::Yuv420 => MAIN,
        Chroma::Yuv422 | Chroma::Yuv444 => RANGE_EXTENSIONS,
    }
}

const fn compatibility_flags(profile: u32) -> u32 {
    let own = 1 << (31 - profile);
    if profile == MAIN {
        own | 1 << (31 - MAIN_10)
    } else {
        own
    }
}

#[cfg(test)]
mod tests;
