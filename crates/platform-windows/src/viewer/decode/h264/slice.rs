use openremote_media::bitstream::BitReader;

use super::params::{ParameterSets, PocType, Pps, Sps};
use crate::error::WindowsError;

const IDR: u8 = 5;
const MAX_MODIFICATIONS: usize = 33;
const MAX_OPERATIONS: usize = 66;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NalHeader {
    pub(crate) ref_idc: u8,
    pub(crate) kind: u8,
}

impl NalHeader {
    pub(crate) fn parse(nal: &[u8]) -> Option<Self> {
        let &first = nal.first()?;
        (first & 0x80 == 0).then_some(Self {
            ref_idc: (first >> 5) & 0x03,
            kind: first & 0x1f,
        })
    }

    pub(crate) fn is_idr(self) -> bool {
        self.kind == IDR
    }

    pub(crate) fn is_reference(self) -> bool {
        self.ref_idc != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mmco {
    ForgetShort { difference: u32 },
    ForgetLong { long_term_pic_num: u32 },
    ShortToLong { difference: u32, index: u32 },
    LimitLong { max_plus1: u32 },
    ForgetAll,
    CurrentToLong { index: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Marking {
    Idr { long_term: bool },
    SlidingWindow,
    Adaptive(Vec<Mmco>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SliceHeader {
    pub(crate) nal: NalHeader,
    pub(crate) intra: bool,
    pub(crate) pps_id: u32,
    pub(crate) frame_num: u32,
    pub(crate) poc_lsb: u32,
    pub(crate) delta_poc_bottom: i32,
    pub(crate) delta_poc: [i32; 2],
    pub(crate) redundant: bool,
    pub(crate) marking: Option<Marking>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliceType {
    P,
    B,
    I,
    Sp,
    Si,
}

impl SliceType {
    fn from_code(code: u32) -> Option<Self> {
        match code {
            0 | 5 => Some(Self::P),
            1 | 6 => Some(Self::B),
            2 | 7 => Some(Self::I),
            3 | 8 => Some(Self::Sp),
            4 | 9 => Some(Self::Si),
            _ => None,
        }
    }

    fn is_intra(self) -> bool {
        matches!(self, Self::I | Self::Si)
    }
}

pub(crate) fn parse(nal: &[u8], sets: &ParameterSets) -> Result<SliceHeader, WindowsError> {
    let header = NalHeader::parse(nal).ok_or(WindowsError::Bitstream)?;
    let mut bits = BitReader::new(&nal[1..]);
    let (kind, pps_id) = read_prefix(&mut bits).ok_or(WindowsError::Bitstream)?;
    let (sps, pps) = sets.active(pps_id)?;
    if !sps.frame_mbs_only {
        return Err(WindowsError::Unsupported("interlaced H.264"));
    }
    read_rest(&mut bits, header, (kind, pps_id), sps, pps).ok_or(WindowsError::Bitstream)
}

fn read_prefix(bits: &mut BitReader) -> Option<(SliceType, u32)> {
    bits.ue()?;
    let kind = SliceType::from_code(bits.ue()?)?;
    Some((kind, bits.ue()?))
}

fn read_rest(
    bits: &mut BitReader,
    nal: NalHeader,
    (kind, pps_id): (SliceType, u32),
    sps: &Sps,
    pps: &Pps,
) -> Option<SliceHeader> {
    if sps.separate_colour_plane {
        bits.skip(2)?;
    }
    let frame_num = bits.bits(sps.log2_max_frame_num)?;
    if nal.is_idr() {
        bits.ue()?;
    }
    let mut poc_lsb = 0;
    let mut delta_poc_bottom = 0;
    let mut delta_poc = [0; 2];
    match &sps.poc {
        PocType::Lsb { log2_max_lsb } => {
            poc_lsb = bits.bits(*log2_max_lsb)?;
            if pps.bottom_field_pic_order_in_frame_present {
                delta_poc_bottom = bits.se()?;
            }
        }
        PocType::Deltas {
            always_zero: false, ..
        } => {
            delta_poc[0] = bits.se()?;
            if pps.bottom_field_pic_order_in_frame_present {
                delta_poc[1] = bits.se()?;
            }
        }
        PocType::Deltas { .. } | PocType::Frames => {}
    }
    let redundant = pps.redundant_pic_cnt_present && bits.ue()? > 0;
    let (l0, l1) = read_active_references(bits, kind, pps)?;
    skip_list_modifications(bits, kind)?;
    let weighted = (pps.weighted_pred && matches!(kind, SliceType::P | SliceType::Sp))
        || (pps.weighted_bipred_idc == 1 && kind == SliceType::B);
    if weighted {
        skip_weight_table(bits, kind, l0, l1, sps.chroma_array_type() != 0)?;
    }
    let marking = if nal.is_reference() {
        Some(read_marking(bits, nal)?)
    } else {
        None
    };
    Some(SliceHeader {
        nal,
        intra: kind.is_intra(),
        pps_id,
        frame_num,
        poc_lsb,
        delta_poc_bottom,
        delta_poc,
        redundant,
        marking,
    })
}

fn read_active_references(bits: &mut BitReader, kind: SliceType, pps: &Pps) -> Option<(u32, u32)> {
    if kind == SliceType::B {
        bits.skip(1)?;
    }
    let mut l0 = pps.num_ref_idx_l0_default_active_minus1;
    let mut l1 = pps.num_ref_idx_l1_default_active_minus1;
    if !kind.is_intra() && bits.flag()? {
        l0 = bits.ue().filter(|&count| count <= 31)?;
        if kind == SliceType::B {
            l1 = bits.ue().filter(|&count| count <= 31)?;
        }
    }
    Some((l0, l1))
}

fn skip_list_modifications(bits: &mut BitReader, kind: SliceType) -> Option<()> {
    let lists = match kind {
        SliceType::I | SliceType::Si => 0,
        SliceType::P | SliceType::Sp => 1,
        SliceType::B => 2,
    };
    for _ in 0..lists {
        if !bits.flag()? {
            continue;
        }
        let mut finished = false;
        for _ in 0..MAX_MODIFICATIONS {
            match bits.ue()? {
                0..=2 => {
                    bits.ue()?;
                }
                3 => {
                    finished = true;
                    break;
                }
                _ => return None,
            }
        }
        if !finished {
            return None;
        }
    }
    Some(())
}

fn skip_weight_table(bits: &mut BitReader, kind: SliceType, l0: u32, l1: u32, chroma: bool) -> Option<()> {
    bits.ue()?;
    if chroma {
        bits.ue()?;
    }
    let lists: &[u32] = if kind == SliceType::B { &[l0, l1] } else { &[l0] };
    for &count in lists {
        for _ in 0..=count {
            if bits.flag()? {
                bits.se()?;
                bits.se()?;
            }
            if chroma && bits.flag()? {
                for _ in 0..4 {
                    bits.se()?;
                }
            }
        }
    }
    Some(())
}

fn read_marking(bits: &mut BitReader, nal: NalHeader) -> Option<Marking> {
    if nal.is_idr() {
        bits.skip(1)?;
        return Some(Marking::Idr {
            long_term: bits.flag()?,
        });
    }
    if !bits.flag()? {
        return Some(Marking::SlidingWindow);
    }
    let mut operations = Vec::new();
    for _ in 0..MAX_OPERATIONS {
        let operation = match bits.ue()? {
            0 => return Some(Marking::Adaptive(operations)),
            1 => Mmco::ForgetShort {
                difference: bits.ue()?,
            },
            2 => Mmco::ForgetLong {
                long_term_pic_num: bits.ue()?,
            },
            3 => Mmco::ShortToLong {
                difference: bits.ue()?,
                index: bits.ue()?,
            },
            4 => Mmco::LimitLong {
                max_plus1: bits.ue()?,
            },
            5 => Mmco::ForgetAll,
            6 => Mmco::CurrentToLong { index: bits.ue()? },
            _ => return None,
        };
        operations.push(operation);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::decode::h264::build::{
        self, FULL_HD, IDR, PLAIN, PpsShape, SliceShape, SpsShape, predicted,
    };

    fn sets(sps: SpsShape, pps: PpsShape) -> ParameterSets {
        let mut sets = ParameterSets::default();
        sets.insert_sps(&build::sps(sps)).unwrap();
        sets.insert_pps(&build::pps(pps)).unwrap();
        sets
    }

    fn header(shape: &SliceShape<'_>) -> SliceHeader {
        parse(&build::slice(shape), &sets(FULL_HD, shape.pps)).unwrap()
    }

    #[test]
    fn nal_headers_split_reference_level_and_kind() {
        let cases = [
            (0x65, Some((3, 5, true, true))),
            (0x41, Some((2, 1, false, true))),
            (0x01, Some((0, 1, false, false))),
            (0x81, None),
        ];
        for (first, expected) in cases {
            let parsed = NalHeader::parse(&[first])
                .map(|nal| (nal.ref_idc, nal.kind, nal.is_idr(), nal.is_reference()));
            assert_eq!(parsed, expected, "{first:#x}");
        }
        assert_eq!(NalHeader::parse(&[]), None);
    }

    #[test]
    fn slice_type_codes_map_to_their_kinds() {
        let kinds = [
            SliceType::P,
            SliceType::B,
            SliceType::I,
            SliceType::Sp,
            SliceType::Si,
        ];
        for (code, kind) in (0..10).zip(kinds.iter().cycle()) {
            assert_eq!(SliceType::from_code(code), Some(*kind), "{code}");
        }
        assert_eq!(SliceType::from_code(10), None);
        assert!(SliceType::I.is_intra() && SliceType::Si.is_intra() && !SliceType::P.is_intra());
    }

    #[test]
    fn idr_slices_are_intra_and_mark_themselves() {
        let parsed = header(&SliceShape { poc_lsb: 4, ..IDR });
        assert!(parsed.intra);
        assert_eq!((parsed.frame_num, parsed.poc_lsb), (0, 4));
        assert_eq!(parsed.marking, Some(Marking::Idr { long_term: false }));
    }

    #[test]
    fn predicted_slices_default_to_the_sliding_window() {
        let parsed = header(&predicted(3, 6));
        assert!(!parsed.intra);
        assert_eq!((parsed.frame_num, parsed.poc_lsb), (3, 6));
        assert_eq!(parsed.marking, Some(Marking::SlidingWindow));
    }

    #[test]
    fn non_reference_slices_carry_no_marking() {
        let parsed = header(&SliceShape {
            ref_idc: 0,
            ..predicted(1, 2)
        });
        assert_eq!(parsed.marking, None);
    }

    #[test]
    fn adaptive_marking_operations_are_read_in_order() {
        let operations: &[(u32, &[u32])] =
            &[(1, &[0]), (2, &[1]), (3, &[0, 2]), (4, &[3]), (6, &[1]), (5, &[])];
        let parsed = header(&SliceShape {
            operations: Some(operations),
            ..predicted(2, 4)
        });
        let expected = vec![
            Mmco::ForgetShort { difference: 0 },
            Mmco::ForgetLong { long_term_pic_num: 1 },
            Mmco::ShortToLong {
                difference: 0,
                index: 2,
            },
            Mmco::LimitLong { max_plus1: 3 },
            Mmco::CurrentToLong { index: 1 },
            Mmco::ForgetAll,
        ];
        assert_eq!(parsed.marking, Some(Marking::Adaptive(expected)));
    }

    #[test]
    fn list_modifications_and_weight_tables_are_skipped() {
        let pps = PpsShape {
            weighted_pred: true,
            ..PLAIN
        };
        let parsed = header(&SliceShape {
            pps,
            modifications: &[(0, 0), (2, 1)],
            operations: Some(&[(1, &[0])]),
            ..predicted(2, 4)
        });
        assert_eq!(
            parsed.marking,
            Some(Marking::Adaptive(vec![Mmco::ForgetShort { difference: 0 }]))
        );
    }

    #[test]
    fn redundant_slices_are_flagged() {
        let pps = PpsShape {
            redundant_pic_cnt_present: true,
            ..PLAIN
        };
        let primary = header(&SliceShape {
            pps,
            ..predicted(1, 2)
        });
        let redundant = header(&SliceShape {
            pps,
            redundant_pic_cnt: 1,
            ..predicted(1, 2)
        });
        assert!(!primary.redundant);
        assert!(redundant.redundant);
    }

    #[test]
    fn interlaced_streams_are_unsupported() {
        let shape = SpsShape {
            frame_mbs_only: false,
            ..FULL_HD
        };
        assert_eq!(
            parse(&build::slice(&IDR), &sets(shape, PLAIN)),
            Err(WindowsError::Unsupported("interlaced H.264"))
        );
    }

    #[test]
    fn slices_for_unknown_picture_sets_are_bitstream_errors() {
        assert_eq!(
            parse(&build::slice(&IDR), &ParameterSets::default()),
            Err(WindowsError::Bitstream)
        );
        assert_eq!(
            parse(&[0x65], &sets(FULL_HD, PLAIN)),
            Err(WindowsError::Bitstream)
        );
    }
}
