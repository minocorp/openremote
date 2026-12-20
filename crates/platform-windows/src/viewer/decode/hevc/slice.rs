use openremote_media::bitstream::BitReader;

use super::{
    params::{LongTermCandidate, ParameterSets, Pps, Sps},
    rps::{self, ShortTermRps},
};
use crate::error::WindowsError;

const BLA_W_LP: u8 = 16;
const BLA_N_LP: u8 = 18;
const IDR_W_RADL: u8 = 19;
const IDR_N_LP: u8 = 20;
const RSV_IRAP_VCL23: u8 = 23;
const RADL_N: u8 = 6;
const RADL_R: u8 = 7;
const RASL_N: u8 = 8;
const RASL_R: u8 = 9;
const RSV_VCL_N14: u8 = 14;
const MAX_LONG_TERM_PICTURES: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NalHeader {
    pub(crate) kind: u8,
    pub(crate) temporal_id: u8,
}

impl NalHeader {
    pub(crate) fn parse(nal: &[u8]) -> Option<Self> {
        let [first, second, ..] = *nal else {
            return None;
        };
        let layer = (u16::from(first & 1) << 5) | u16::from(second >> 3);
        if first & 0x80 != 0 || layer != 0 {
            return None;
        }
        Some(Self {
            kind: (first >> 1) & 0x3f,
            temporal_id: (second & 0x07).checked_sub(1)?,
        })
    }

    pub(crate) fn is_irap(self) -> bool {
        (BLA_W_LP..=RSV_IRAP_VCL23).contains(&self.kind)
    }

    pub(crate) fn is_idr(self) -> bool {
        matches!(self.kind, IDR_W_RADL | IDR_N_LP)
    }

    pub(crate) fn is_bla(self) -> bool {
        (BLA_W_LP..=BLA_N_LP).contains(&self.kind)
    }

    pub(crate) fn is_rasl(self) -> bool {
        matches!(self.kind, RASL_N | RASL_R)
    }

    pub(crate) fn is_radl(self) -> bool {
        matches!(self.kind, RADL_N | RADL_R)
    }

    pub(crate) fn is_sub_layer_non_reference(self) -> bool {
        self.kind <= RSV_VCL_N14 && self.kind.is_multiple_of(2)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SliceType {
    B,
    P,
    I,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LongTermEntry {
    pub(crate) poc_lsb: u32,
    pub(crate) used: bool,
    pub(crate) msb_cycle: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PictureHeader {
    pub(crate) poc_lsb: u32,
    pub(crate) short_term: ShortTermRps,
    pub(crate) short_term_bits: u32,
    pub(crate) reference_deltas: u32,
    pub(crate) long_term: Vec<LongTermEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Segment {
    Dependent,
    Independent { kind: SliceType, picture: PictureHeader },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SliceHeader {
    pub(crate) nal: NalHeader,
    pub(crate) first_in_picture: bool,
    pub(crate) pps_id: u32,
    pub(crate) segment: Segment,
}

pub(crate) fn parse(nal: &[u8], sets: &ParameterSets) -> Result<SliceHeader, WindowsError> {
    let header = NalHeader::parse(nal).ok_or(WindowsError::Bitstream)?;
    let mut bits = BitReader::new(&nal[2..]);
    let (first_in_picture, pps_id) = read_prefix(&mut bits, header).ok_or(WindowsError::Bitstream)?;
    let (sps, pps) = sets.active(pps_id)?;
    let segment =
        read_segment(&mut bits, header, first_in_picture, sps, pps).ok_or(WindowsError::Bitstream)?;
    Ok(SliceHeader {
        nal: header,
        first_in_picture,
        pps_id,
        segment,
    })
}

fn read_prefix(bits: &mut BitReader, header: NalHeader) -> Option<(bool, u32)> {
    let first_in_picture = bits.flag()?;
    if header.is_irap() {
        bits.skip(1)?;
    }
    Some((first_in_picture, bits.ue()?))
}

fn read_segment(
    bits: &mut BitReader,
    header: NalHeader,
    first: bool,
    sps: &Sps,
    pps: &Pps,
) -> Option<Segment> {
    if !first {
        let dependent = pps.dependent_slice_segments && bits.flag()?;
        bits.skip(usize::try_from(ceil_log2(sps.pic_size_in_ctbs())).ok()?)?;
        if dependent {
            return Some(Segment::Dependent);
        }
    }
    read_independent(bits, header, sps, pps)
}

fn read_independent(bits: &mut BitReader, header: NalHeader, sps: &Sps, pps: &Pps) -> Option<Segment> {
    bits.skip(usize::try_from(pps.num_extra_slice_header_bits).ok()?)?;
    let kind = match bits.ue()? {
        0 => SliceType::B,
        1 => SliceType::P,
        2 => SliceType::I,
        _ => return None,
    };
    if pps.output_flag_present {
        bits.skip(1)?;
    }
    if sps.separate_colour_plane {
        bits.skip(2)?;
    }
    let picture = if header.is_idr() {
        PictureHeader::default()
    } else {
        read_picture(bits, sps)?
    };
    Some(Segment::Independent { kind, picture })
}

fn read_picture(bits: &mut BitReader, sps: &Sps) -> Option<PictureHeader> {
    let poc_lsb = bits.bits(sps.log2_max_poc_lsb)?;
    let (short_term, short_term_bits, reference_deltas) = if bits.flag()? {
        let sets = &sps.short_term_sets;
        let index = if sets.len() > 1 {
            bits.bits(ceil_log2(u32::try_from(sets.len()).ok()?))?
        } else {
            0
        };
        (sets.get(usize::try_from(index).ok()?)?.clone(), 0, 0)
    } else {
        let start = bits.position();
        let parsed = rps::parse(bits, &sps.short_term_sets, true)?;
        let consumed = u32::try_from(bits.position() - start).ok()?;
        (parsed.rps, consumed, parsed.reference_deltas)
    };
    let long_term = match &sps.long_term_candidates {
        Some(candidates) => read_long_term(bits, candidates, sps.log2_max_poc_lsb)?,
        None => Vec::new(),
    };
    Some(PictureHeader {
        poc_lsb,
        short_term,
        short_term_bits,
        reference_deltas,
        long_term,
    })
}

fn read_long_term(
    bits: &mut BitReader,
    candidates: &[LongTermCandidate],
    log2_max_poc_lsb: u32,
) -> Option<Vec<LongTermEntry>> {
    let candidate_count = u32::try_from(candidates.len()).ok()?;
    let from_sps = if candidate_count > 0 {
        bits.ue().filter(|&count| count <= candidate_count)?
    } else {
        0
    };
    let explicit = bits
        .ue()
        .filter(|&count| count + from_sps <= MAX_LONG_TERM_PICTURES)?;
    let mut cycle = 0_u32;
    let mut entries = Vec::new();
    for index in 0..from_sps + explicit {
        let (poc_lsb, used) = if index < from_sps {
            let chosen = if candidate_count > 1 {
                bits.bits(ceil_log2(candidate_count))?
            } else {
                0
            };
            let candidate = candidates.get(usize::try_from(chosen).ok()?)?;
            (candidate.poc_lsb, candidate.used)
        } else {
            (bits.bits(log2_max_poc_lsb)?, bits.flag()?)
        };
        let present = bits.flag()?;
        let delta = if present { bits.ue()? } else { 0 };
        cycle = if index == 0 || index == from_sps {
            delta
        } else {
            cycle.checked_add(delta)?
        };
        entries.push(LongTermEntry {
            poc_lsb,
            used,
            msb_cycle: present.then_some(cycle),
        });
    }
    Some(entries)
}

pub(crate) fn ceil_log2(value: u32) -> u32 {
    value.max(1).next_power_of_two().trailing_zeros()
}

#[cfg(test)]
mod tests {
    use openremote_media::bitstream::{RECORDED, nal_units};

    use super::*;

    #[test]
    fn nal_headers_classify_picture_kinds() {
        let cases = [
            (1, [false, false, false, false, false, false]),
            (0, [false, false, false, false, false, true]),
            (8, [false, false, false, true, false, true]),
            (6, [false, false, false, false, true, true]),
            (16, [true, false, true, false, false, false]),
            (19, [true, true, false, false, false, false]),
            (20, [true, true, false, false, false, false]),
            (21, [true, false, false, false, false, false]),
        ];
        for (kind, expected) in cases {
            let nal = NalHeader::parse(&[kind << 1, 1]).unwrap();
            let actual = [
                nal.is_irap(),
                nal.is_idr(),
                nal.is_bla(),
                nal.is_rasl(),
                nal.is_radl(),
                nal.is_sub_layer_non_reference(),
            ];
            assert_eq!(actual, expected, "{kind}");
        }
    }

    #[test]
    fn nal_headers_reject_forbidden_bits_and_enhancement_layers() {
        assert_eq!(NalHeader::parse(&[0x80, 1]), None);
        assert_eq!(NalHeader::parse(&[0x02, 0x09]), None);
        assert_eq!(NalHeader::parse(&[0x02]), None);
        assert_eq!(
            NalHeader::parse(&[0x02, 0x03]),
            Some(NalHeader {
                kind: 1,
                temporal_id: 2
            })
        );
    }

    #[test]
    fn ceil_log2_counts_the_bits_an_address_needs() {
        let cases = [
            (0, 0),
            (1, 0),
            (2, 1),
            (3, 2),
            (4, 2),
            (5, 3),
            (510, 9),
            (512, 9),
            (513, 10),
        ];
        for (value, bits) in cases {
            assert_eq!(ceil_log2(value), bits, "{value}");
        }
    }

    #[test]
    fn recorded_keyframe_slices_are_independent_intra_segments() {
        for keyframe in RECORDED
            .iter()
            .filter(|frame| frame.codec == openremote_media::Codec::Hevc)
        {
            let mut sets = ParameterSets::default();
            let mut headers = Vec::new();
            for nal in nal_units(keyframe.annexb) {
                match nal[0] >> 1 {
                    33 => sets.insert_sps(nal).unwrap(),
                    34 => sets.insert_pps(nal).unwrap(),
                    0..=21 => headers.push(parse(nal, &sets).unwrap()),
                    _ => {}
                }
            }
            assert!(headers[0].first_in_picture);
            assert!(headers[1..].iter().all(|header| !header.first_in_picture));
            for header in &headers {
                assert!(header.nal.is_idr());
                assert!(matches!(
                    header.segment,
                    Segment::Dependent
                        | Segment::Independent {
                            kind: SliceType::I,
                            ..
                        }
                ));
            }
        }
    }

    #[test]
    fn slices_for_unknown_picture_sets_are_bitstream_errors() {
        let slice = nal_units(RECORDED[2].annexb)
            .find(|nal| nal[0] >> 1 == 20)
            .unwrap();
        assert_eq!(
            parse(slice, &ParameterSets::default()),
            Err(WindowsError::Bitstream)
        );
    }
}
