use openremote_media::bitstream::{BitWriter, push_nal, with_emulation_prevention};

const SPS_HEADER: u8 = 0x67;
const PPS_HEADER: u8 = 0x68;
const LEVEL: u32 = 40;

#[derive(Debug, Clone, Copy)]
pub(crate) struct SpsShape {
    pub(crate) chroma_format_idc: u32,
    pub(crate) width_in_mbs: u32,
    pub(crate) height_in_mbs: u32,
    pub(crate) frame_mbs_only: bool,
    pub(crate) crop_bottom: u32,
}

pub(crate) const FULL_HD: SpsShape = SpsShape {
    chroma_format_idc: 1,
    width_in_mbs: 120,
    height_in_mbs: 68,
    frame_mbs_only: true,
    crop_bottom: 4,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct PpsShape {
    pub(crate) slice_groups_minus1: u32,
    pub(crate) weighted_pred: bool,
    pub(crate) redundant_pic_cnt_present: bool,
}

pub(crate) const PLAIN: PpsShape = PpsShape {
    slice_groups_minus1: 0,
    weighted_pred: false,
    redundant_pic_cnt_present: false,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct SliceShape<'a> {
    pub(crate) ref_idc: u8,
    pub(crate) idr: bool,
    pub(crate) frame_num: u32,
    pub(crate) poc_lsb: u32,
    pub(crate) pps: PpsShape,
    pub(crate) redundant_pic_cnt: u32,
    pub(crate) modifications: &'a [(u32, u32)],
    pub(crate) operations: Option<&'a [(u32, &'a [u32])]>,
}

pub(crate) const IDR: SliceShape<'static> = SliceShape {
    ref_idc: 3,
    idr: true,
    frame_num: 0,
    poc_lsb: 0,
    pps: PLAIN,
    redundant_pic_cnt: 0,
    modifications: &[],
    operations: None,
};

pub(crate) fn predicted(frame_num: u32, poc_lsb: u32) -> SliceShape<'static> {
    SliceShape {
        ref_idc: 2,
        idr: false,
        frame_num,
        poc_lsb,
        ..IDR
    }
}

fn finish(header: u8, mut writer: BitWriter) -> Vec<u8> {
    writer.trailing_bits();
    let mut nal = vec![header];
    nal.extend(with_emulation_prevention(&writer.into_rbsp()));
    nal
}

pub(crate) fn sps(shape: SpsShape) -> Vec<u8> {
    let mut writer = BitWriter::default();
    writer.bits(100, 8);
    writer.bits(0, 8);
    writer.bits(LEVEL, 8);
    writer.ue(0);
    writer.ue(shape.chroma_format_idc);
    if shape.chroma_format_idc == 3 {
        writer.flag(false);
    }
    writer.ue(0);
    writer.ue(0);
    writer.flag(false);
    writer.flag(false);
    writer.ue(0);
    writer.ue(0);
    writer.ue(2);
    writer.ue(2);
    writer.flag(false);
    writer.ue(shape.width_in_mbs - 1);
    let map_units = if shape.frame_mbs_only {
        shape.height_in_mbs
    } else {
        shape.height_in_mbs / 2
    };
    writer.ue(map_units - 1);
    writer.flag(shape.frame_mbs_only);
    if !shape.frame_mbs_only {
        writer.flag(false);
    }
    writer.flag(true);
    writer.flag(shape.crop_bottom > 0);
    if shape.crop_bottom > 0 {
        writer.ue(0);
        writer.ue(0);
        writer.ue(0);
        writer.ue(shape.crop_bottom);
    }
    writer.flag(false);
    finish(SPS_HEADER, writer)
}

pub(crate) fn pps(shape: PpsShape) -> Vec<u8> {
    let mut writer = BitWriter::default();
    writer.ue(0);
    writer.ue(0);
    writer.flag(true);
    writer.flag(false);
    writer.ue(shape.slice_groups_minus1);
    writer.ue(0);
    writer.ue(0);
    writer.flag(shape.weighted_pred);
    writer.bits(0, 2);
    writer.se(0);
    writer.se(0);
    writer.se(0);
    writer.flag(true);
    writer.flag(false);
    writer.flag(shape.redundant_pic_cnt_present);
    finish(PPS_HEADER, writer)
}

pub(crate) fn slice(shape: &SliceShape<'_>) -> Vec<u8> {
    let mut writer = BitWriter::default();
    writer.ue(0);
    writer.ue(if shape.idr { 7 } else { 5 });
    writer.ue(0);
    writer.bits(shape.frame_num, 4);
    if shape.idr {
        writer.ue(0);
    }
    writer.bits(shape.poc_lsb, 6);
    if shape.pps.redundant_pic_cnt_present {
        writer.ue(shape.redundant_pic_cnt);
    }
    if !shape.idr {
        write_prediction(&mut writer, shape);
    }
    if shape.ref_idc > 0 {
        write_marking(&mut writer, shape);
    }
    writer.se(0);
    writer.bits(0xa5, 8);
    let kind = if shape.idr { 5 } else { 1 };
    finish((shape.ref_idc << 5) | kind, writer)
}

fn write_prediction(writer: &mut BitWriter, shape: &SliceShape<'_>) {
    writer.flag(false);
    writer.flag(!shape.modifications.is_empty());
    if !shape.modifications.is_empty() {
        for &(operation, value) in shape.modifications {
            writer.ue(operation);
            writer.ue(value);
        }
        writer.ue(3);
    }
    if shape.pps.weighted_pred {
        writer.ue(0);
        writer.ue(0);
        writer.flag(true);
        writer.se(1);
        writer.se(0);
        writer.flag(true);
        for _ in 0..4 {
            writer.se(0);
        }
    }
}

fn write_marking(writer: &mut BitWriter, shape: &SliceShape<'_>) {
    if shape.idr {
        writer.flag(false);
        writer.flag(false);
        return;
    }
    writer.flag(shape.operations.is_some());
    for &(operation, arguments) in shape.operations.unwrap_or_default() {
        writer.ue(operation);
        for &argument in arguments {
            writer.ue(argument);
        }
    }
    if shape.operations.is_some() {
        writer.ue(0);
    }
}

pub(crate) fn access_unit(nals: &[Vec<u8>]) -> Vec<u8> {
    let mut stream = Vec::new();
    for nal in nals {
        push_nal(&mut stream, nal);
    }
    stream
}
