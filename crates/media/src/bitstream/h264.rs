use super::{
    chroma::chroma_format_idc,
    sequence::{Sequence, crop, push_parameter_set, write_crop, write_vui_signal},
    writer::BitWriter,
};
use crate::types::{Chroma, Size};

const SPS: u8 = 0x67;
const PPS: u8 = 0x68;
const HIGH: u32 = 100;
const HIGH_444_PREDICTIVE: u32 = 244;
const CONSTRAINED_HIGH_FLAGS: u32 = 0b0000_1100;
const UNRESTRICTED_MV_LENGTH_LOG2: u32 = 15;
const POC_FROM_FRAME_NUM: u32 = 2;
const MACROBLOCK: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct H264Coding {
    pub coded: Size,
    pub cabac: bool,
    pub transform_8x8: bool,
    pub log2_max_frame_num: u8,
}

pub fn h264_parameter_sets(sequence: &Sequence, coding: &H264Coding) -> Vec<u8> {
    let mut stream = Vec::new();
    push_parameter_set(&mut stream, &[SPS], &sps(sequence, coding));
    push_parameter_set(&mut stream, &[PPS], &pps(coding));
    stream
}

fn sps(sequence: &Sequence, coding: &H264Coding) -> Vec<u8> {
    let coded = Size::new(
        coding.coded.w.next_multiple_of(MACROBLOCK),
        coding.coded.h.next_multiple_of(MACROBLOCK),
    );
    let profile = profile(sequence.chroma);
    let mut bits = BitWriter::default();
    bits.bits(profile, 8);
    bits.bits(constraint_flags(profile), 8);
    bits.bits(u32::from(sequence.level_idc), 8);
    bits.ue(0);
    let chroma_format = chroma_format_idc(sequence.chroma);
    bits.ue(chroma_format);
    if chroma_format == 3 {
        bits.flag(false);
    }
    bits.ue(0);
    bits.ue(0);
    bits.flag(false);
    bits.flag(false);
    bits.ue(u32::from(coding.log2_max_frame_num.saturating_sub(4)));
    bits.ue(POC_FROM_FRAME_NUM);
    bits.ue(u32::from(sequence.references));
    bits.flag(false);
    bits.ue((coded.w / MACROBLOCK).saturating_sub(1));
    bits.ue((coded.h / MACROBLOCK).saturating_sub(1));
    bits.flag(true);
    bits.flag(true);
    write_crop(&mut bits, crop(sequence.chroma, sequence.size, coded));
    bits.flag(true);
    vui(&mut bits, sequence);
    bits.trailing_bits();
    bits.into_rbsp()
}

fn pps(coding: &H264Coding) -> Vec<u8> {
    let mut bits = BitWriter::default();
    bits.ue(0);
    bits.ue(0);
    bits.flag(coding.cabac);
    bits.flag(false);
    bits.ue(0);
    bits.ue(0);
    bits.ue(0);
    bits.flag(false);
    bits.bits(0, 2);
    bits.se(0);
    bits.se(0);
    bits.se(0);
    bits.flag(true);
    bits.flag(false);
    bits.flag(false);
    bits.flag(coding.transform_8x8);
    bits.flag(false);
    bits.se(0);
    bits.trailing_bits();
    bits.into_rbsp()
}

fn vui(bits: &mut BitWriter, sequence: &Sequence) {
    write_vui_signal(bits, sequence);
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
    bits.flag(false);
    bits.flag(true);
    bits.flag(true);
    bits.ue(0);
    bits.ue(0);
    bits.ue(UNRESTRICTED_MV_LENGTH_LOG2);
    bits.ue(UNRESTRICTED_MV_LENGTH_LOG2);
    bits.ue(0);
    bits.ue(u32::from(sequence.references));
}

const fn profile(chroma: Chroma) -> u32 {
    match chroma {
        Chroma::Yuv444 => HIGH_444_PREDICTIVE,
        Chroma::Yuv420 | Chroma::Yuv422 => HIGH,
    }
}

const fn constraint_flags(profile: u32) -> u32 {
    if profile == HIGH {
        CONSTRAINED_HIGH_FLAGS
    } else {
        0
    }
}

#[cfg(test)]
mod tests;
