use openremote_media::{Chroma, bitstream::nal_units};

use super::{
    dpb::{Dpb, Step},
    dxva::{self, Picture},
    params::{ParameterSets, Sps},
    slice::{self, NalHeader, PictureHeader, Segment, SliceHeader, SliceType},
};
use crate::{
    error::WindowsError,
    viewer::decode::{
        job::{Arguments, Bitstream, Geometry, Job},
        slots::SlotPool,
    },
};

const SPS: u8 = 33;
const PPS: u8 = 34;
const END_OF_SEQUENCE: u8 = 36;
const END_OF_BITSTREAM: u8 = 37;
const PRESENTATION_SLACK: usize = 2;

#[derive(Debug)]
pub(crate) struct HevcStream {
    chroma: Chroma,
    sets: ParameterSets,
    dpb: Dpb,
    slots: SlotPool,
    geometry: Option<Geometry>,
    feedback: u32,
}

impl HevcStream {
    pub(crate) fn new(chroma: Chroma) -> Self {
        Self {
            chroma,
            sets: ParameterSets::default(),
            dpb: Dpb::default(),
            slots: SlotPool::new(0),
            geometry: None,
            feedback: 0,
        }
    }

    pub(crate) fn decode(&mut self, annexb: &[u8]) -> Result<Option<Job>, WindowsError> {
        let (slices, ends_sequence) = self.collect(annexb)?;
        let job = if slices.is_empty() {
            None
        } else {
            self.picture(&slices)?
        };
        if ends_sequence {
            self.dpb.restart();
        }
        Ok(job)
    }

    fn collect<'a>(&mut self, annexb: &'a [u8]) -> Result<(Vec<&'a [u8]>, bool), WindowsError> {
        let mut slices = Vec::new();
        let mut ends_sequence = false;
        for nal in nal_units(annexb) {
            let Some(header) = NalHeader::parse(nal) else {
                continue;
            };
            match header.kind {
                SPS => self.sets.insert_sps(nal)?,
                PPS => self.sets.insert_pps(nal)?,
                END_OF_SEQUENCE | END_OF_BITSTREAM => ends_sequence = true,
                0..=9 | 16..=21 => slices.push(nal),
                _ => {}
            }
        }
        Ok((slices, ends_sequence))
    }

    fn picture(&mut self, slices: &[&[u8]]) -> Result<Option<Job>, WindowsError> {
        let headers = slices
            .iter()
            .map(|nal| slice::parse(nal, &self.sets))
            .collect::<Result<Vec<_>, _>>()?;
        let (first, picture) = picture_header(&headers)?;
        let (sps, pps) = self.sets.active(first.pps_id)?;
        check_format(sps, self.chroma)?;
        let geometry = geometry(sps)?;
        if self.geometry != Some(geometry) {
            if !first.nal.is_irap() {
                return Err(WindowsError::Bitstream);
            }
            self.geometry = Some(geometry);
            self.slots = SlotPool::new(geometry.slots);
            self.dpb.restart();
        }
        let Step::Decode { poc, sets } = self.dpb.begin(first.nal, picture, sps.log2_max_poc_lsb)? else {
            return Ok(None);
        };
        let references = self.dpb.slots();
        let target = self.slots.acquire(&references).ok_or(WindowsError::Bitstream)?;
        self.feedback = self.feedback.checked_add(1).unwrap_or(1);
        let params = dxva::picture_parameters(&Picture {
            sps,
            pps,
            nal: first.nal,
            header: picture,
            intra: headers.iter().all(is_intra),
            poc,
            target,
            references: self.dpb.references(),
            sets: &sets,
            feedback: self.feedback,
        });
        let matrix = sps
            .scaling_lists
            .as_ref()
            .map(|lists| dxva::quantization_matrix(pps.scaling_lists.as_ref().unwrap_or(lists)));
        let arguments = if self.chroma == Chroma::Yuv444 {
            Arguments::HevcRangeExtension {
                picture: dxva::range_extension(params, sps, pps),
                matrix,
            }
        } else {
            Arguments::Hevc {
                picture: params,
                matrix,
            }
        };
        let bitstream = Bitstream::from_slices(slices.iter().copied())?;
        self.dpb.finish(poc, target)?;
        Ok(Some(Job {
            geometry,
            arguments,
            bitstream,
            target,
            references,
        }))
    }
}

fn picture_header(headers: &[SliceHeader]) -> Result<(&SliceHeader, &PictureHeader), WindowsError> {
    let (first, rest) = headers.split_first().ok_or(WindowsError::Bitstream)?;
    let Segment::Independent { picture, .. } = &first.segment else {
        return Err(WindowsError::Bitstream);
    };
    let consistent = first.first_in_picture
        && rest.iter().all(|header| {
            !header.first_in_picture && header.pps_id == first.pps_id && header.nal == first.nal
        });
    if consistent {
        Ok((first, picture))
    } else {
        Err(WindowsError::Bitstream)
    }
}

fn is_intra(header: &SliceHeader) -> bool {
    matches!(
        header.segment,
        Segment::Dependent
            | Segment::Independent {
                kind: SliceType::I,
                ..
            }
    )
}

fn check_format(sps: &Sps, chroma: Chroma) -> Result<(), WindowsError> {
    let expected_idc = if chroma == Chroma::Yuv444 { 3 } else { 1 };
    let matches = sps.chroma_format_idc == expected_idc
        && !sps.separate_colour_plane
        && sps.bit_depth_luma == 8
        && sps.bit_depth_chroma == 8;
    if matches {
        Ok(())
    } else {
        Err(WindowsError::Unsupported(
            "an HEVC stream whose format differs from the negotiated one",
        ))
    }
}

fn geometry(sps: &Sps) -> Result<Geometry, WindowsError> {
    let pictures = usize::try_from(sps.max_dec_pic_buffering).map_err(|_| WindowsError::Bitstream)?;
    Ok(Geometry {
        coded: sps.coded,
        visible: sps.visible,
        slots: pictures + PRESENTATION_SLACK,
    })
}

#[cfg(test)]
mod tests {
    use openremote_media::{
        Codec,
        bitstream::{BitWriter, RECORDED, push_nal, with_emulation_prevention},
    };

    use super::*;
    use crate::viewer::decode::{
        dxva::UNUSED_ENTRY,
        hevc::{dxva::HevcPictureParameters, slice::ceil_log2},
    };

    const PICTURE_KIND_SHIFT: u32 = 16;
    const TRAIL_R: [u8; 2] = [0x02, 0x01];
    const END_OF_SEQUENCE_NAL: [u8; 2] = [0x48, 0x01];

    fn recorded(chroma: Chroma) -> &'static [u8] {
        RECORDED
            .iter()
            .find(|frame| frame.codec == Codec::Hevc && frame.chroma == chroma)
            .unwrap()
            .annexb
    }

    fn started() -> HevcStream {
        let mut stream = HevcStream::new(Chroma::Yuv420);
        stream.decode(recorded(Chroma::Yuv420)).unwrap().unwrap();
        stream
    }

    fn trailing_slice(stream: &HevcStream, poc_lsb: u32, address: Option<u32>) -> Vec<u8> {
        let (sps, pps) = stream.sets.active(0).unwrap();
        let mut writer = BitWriter::default();
        writer.flag(address.is_none());
        writer.ue(pps.id);
        if let Some(address) = address {
            if pps.dependent_slice_segments {
                writer.flag(false);
            }
            writer.bits(address, ceil_log2(sps.pic_size_in_ctbs()));
        }
        writer.bits(0, pps.num_extra_slice_header_bits);
        writer.ue(1);
        if pps.output_flag_present {
            writer.flag(true);
        }
        writer.bits(poc_lsb, sps.log2_max_poc_lsb);
        writer.flag(false);
        if !sps.short_term_sets.is_empty() {
            writer.flag(false);
        }
        writer.ue(1);
        writer.ue(0);
        writer.ue(0);
        writer.flag(true);
        if let Some(candidates) = &sps.long_term_candidates {
            if !candidates.is_empty() {
                writer.ue(0);
            }
            writer.ue(0);
        }
        writer.bits(0xa5, 8);
        writer.trailing_bits();
        let mut nal = TRAIL_R.to_vec();
        nal.extend(with_emulation_prevention(&writer.into_rbsp()));
        nal
    }

    fn access_unit(nals: &[Vec<u8>]) -> Vec<u8> {
        let mut stream = Vec::new();
        for nal in nals {
            push_nal(&mut stream, nal);
        }
        stream
    }

    fn trailing(stream: &HevcStream, poc_lsb: u32) -> Vec<u8> {
        access_unit(&[trailing_slice(stream, poc_lsb, None)])
    }

    fn parameters(job: &Job) -> HevcPictureParameters {
        match job.arguments {
            Arguments::Hevc { picture, .. } => picture,
            Arguments::HevcRangeExtension { picture, .. } => picture.params,
            Arguments::H264 { .. } => panic!("not an HEVC job"),
        }
    }

    fn picture_kind(parameters: &HevcPictureParameters) -> u32 {
        ({ parameters.coding_setting_picture_property_flags } >> PICTURE_KIND_SHIFT) & 0b111
    }

    #[test]
    fn the_recorded_420_keyframe_becomes_an_intra_picture_in_the_first_slot() {
        let mut stream = HevcStream::new(Chroma::Yuv420);
        let job = stream.decode(recorded(Chroma::Yuv420)).unwrap().unwrap();
        let parameters = parameters(&job);
        assert!(matches!(job.arguments, Arguments::Hevc { .. }));
        assert_eq!((job.target, job.references.clone()), (0, Vec::new()));
        assert_eq!(picture_kind(&parameters), 0b111);
        assert_eq!({ parameters.curr_pic_order_cnt_val }, 0);
        assert_eq!({ parameters.curr_pic }, 0);
        let (sps, _) = stream.sets.active(0).unwrap();
        assert_eq!(job.geometry.visible, sps.visible);
        assert_eq!(job.bitstream.bytes().len() % 128, 0);
    }

    #[test]
    fn the_recorded_444_keyframe_carries_range_extension_parameters() {
        let job = HevcStream::new(Chroma::Yuv444)
            .decode(recorded(Chroma::Yuv444))
            .unwrap()
            .unwrap();
        assert!(matches!(job.arguments, Arguments::HevcRangeExtension { .. }));
        assert_eq!(picture_kind(&parameters(&job)), 0b111);
    }

    #[test]
    fn streams_that_differ_from_the_negotiated_format_are_unsupported() {
        let cases = [
            (Chroma::Yuv420, Chroma::Yuv444),
            (Chroma::Yuv420, Chroma::Yuv422),
            (Chroma::Yuv444, Chroma::Yuv420),
        ];
        for (negotiated, recorded_chroma) in cases {
            let result = HevcStream::new(negotiated).decode(recorded(recorded_chroma));
            assert!(
                matches!(result, Err(WindowsError::Unsupported(_))),
                "{negotiated:?} {recorded_chroma:?}"
            );
        }
    }

    #[test]
    fn a_trailing_picture_references_the_keyframe_slot() {
        let mut stream = started();
        let job = stream.decode(&trailing(&stream, 1)).unwrap().unwrap();
        let parameters = parameters(&job);
        assert_eq!((job.target, job.references.clone()), (1, vec![0]));
        assert_eq!(picture_kind(&parameters), 0);
        assert_eq!({ parameters.curr_pic_order_cnt_val }, 1);
        assert_eq!(parameters.ref_pic_list[..2], [0, UNUSED_ENTRY]);
        assert_eq!(parameters.ref_pic_set_st_curr_before[..2], [0, UNUSED_ENTRY]);
        assert!({ parameters.num_bits_for_short_term_rps_in_slice } > 0);
    }

    #[test]
    fn a_low_delay_chain_keeps_only_the_previous_picture() {
        let mut stream = started();
        stream.decode(&trailing(&stream, 1)).unwrap().unwrap();
        let job = stream.decode(&trailing(&stream, 2)).unwrap().unwrap();
        assert_eq!((job.target, job.references), (2, vec![1]));
    }

    #[test]
    fn every_slice_segment_of_a_picture_lands_in_one_job() {
        let mut stream = started();
        let picture = access_unit(&[
            trailing_slice(&stream, 1, None),
            trailing_slice(&stream, 1, Some(1)),
        ]);
        let job = stream.decode(&picture).unwrap().unwrap();
        assert_eq!(job.bitstream.slices().len(), 2);
    }

    #[test]
    fn slices_that_disagree_about_their_picture_are_bitstream_errors() {
        let mut stream = started();
        let picture = access_unit(&[trailing_slice(&stream, 1, None), trailing_slice(&stream, 1, None)]);
        assert_eq!(stream.decode(&picture), Err(WindowsError::Bitstream));
    }

    #[test]
    fn parameter_sets_alone_produce_no_picture_and_trailing_pictures_wait_for_a_keyframe() {
        let parameter_sets: Vec<Vec<u8>> = nal_units(recorded(Chroma::Yuv420))
            .filter(|nal| (32..=34).contains(&(nal[0] >> 1)))
            .map(<[u8]>::to_vec)
            .collect();
        let mut stream = HevcStream::new(Chroma::Yuv420);
        assert_eq!(stream.decode(&access_unit(&parameter_sets)), Ok(None));
        assert_eq!(stream.decode(&trailing(&stream, 1)), Err(WindowsError::Bitstream));
    }

    #[test]
    fn the_end_of_a_sequence_requires_a_new_keyframe() {
        let mut stream = HevcStream::new(Chroma::Yuv420);
        let mut first = recorded(Chroma::Yuv420).to_vec();
        first.extend(access_unit(&[END_OF_SEQUENCE_NAL.to_vec()]));
        stream.decode(&first).unwrap().unwrap();
        assert_eq!(stream.decode(&trailing(&stream, 1)), Err(WindowsError::Bitstream));
        assert!(stream.decode(recorded(Chroma::Yuv420)).unwrap().is_some());
    }
}
