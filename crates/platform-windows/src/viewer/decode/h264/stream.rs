use openremote_media::bitstream::nal_units;

use super::{
    dpb::Dpb,
    dxva::{self, Picture},
    params::{ParameterSets, Sps},
    slice::{self, NalHeader, SliceHeader},
};
use crate::{
    error::WindowsError,
    viewer::decode::{
        job::{Arguments, Bitstream, Geometry, Job},
        slots::SlotPool,
    },
};

const NON_IDR: u8 = 1;
const PARTITION_A: u8 = 2;
const PARTITION_C: u8 = 4;
const IDR: u8 = 5;
const SPS: u8 = 7;
const PPS: u8 = 8;
const END_OF_SEQUENCE: u8 = 10;
const END_OF_STREAM: u8 = 11;
const PRESENTATION_SLACK: usize = 2;

#[derive(Debug)]
pub(crate) struct H264Stream {
    sets: ParameterSets,
    dpb: Dpb,
    slots: SlotPool,
    geometry: Option<Geometry>,
    feedback: u32,
}

impl H264Stream {
    pub(crate) fn new() -> Self {
        Self {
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
            Some(self.picture(&slices)?)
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
                NON_IDR | IDR => slices.push(nal),
                PARTITION_A..=PARTITION_C => {
                    return Err(WindowsError::Unsupported("H.264 data partitioning"));
                }
                END_OF_SEQUENCE | END_OF_STREAM => ends_sequence = true,
                _ => {}
            }
        }
        Ok((slices, ends_sequence))
    }

    fn picture(&mut self, slices: &[&[u8]]) -> Result<Job, WindowsError> {
        let parsed = slices
            .iter()
            .map(|nal| slice::parse(nal, &self.sets).map(|header| (header, *nal)))
            .collect::<Result<Vec<_>, _>>()?;
        let primary: Vec<(SliceHeader, &[u8])> = parsed
            .into_iter()
            .filter(|(header, _)| !header.redundant)
            .collect();
        let first = consistent_first(&primary)?;
        let (sps, pps) = self.sets.active(first.pps_id)?;
        check_format(sps)?;
        let geometry = geometry(sps)?;
        if self.geometry != Some(geometry) {
            if !first.nal.is_idr() {
                return Err(WindowsError::Bitstream);
            }
            self.geometry = Some(geometry);
            self.slots = SlotPool::new(geometry.slots);
        }
        let counts = self.dpb.begin(sps, first)?;
        let references = self.dpb.slots();
        let target = self.slots.acquire(&references).ok_or(WindowsError::Bitstream)?;
        self.feedback = self.feedback.checked_add(1).unwrap_or(1);
        let picture = dxva::picture_parameters(&Picture {
            sps,
            pps,
            header: first,
            intra: primary.iter().all(|(header, _)| header.intra),
            counts,
            target,
            frames: self.dpb.frames(),
            feedback: self.feedback,
        });
        let arguments = Arguments::H264 {
            picture,
            matrix: dxva::quantization_matrix(&pps.scaling),
        };
        let bitstream = Bitstream::from_slices(primary.iter().map(|(_, nal)| *nal))?;
        self.dpb.finish(sps, first, counts, target)?;
        Ok(Job {
            geometry,
            arguments,
            bitstream,
            target,
            references,
        })
    }
}

fn consistent_first<'a>(slices: &'a [(SliceHeader, &[u8])]) -> Result<&'a SliceHeader, WindowsError> {
    let ((first, _), rest) = slices.split_first().ok_or(WindowsError::Bitstream)?;
    let consistent = rest.iter().all(|(header, _)| {
        header.pps_id == first.pps_id
            && header.frame_num == first.frame_num
            && header.nal.kind == first.nal.kind
            && header.nal.is_reference() == first.nal.is_reference()
    });
    if consistent {
        Ok(first)
    } else {
        Err(WindowsError::Bitstream)
    }
}

fn check_format(sps: &Sps) -> Result<(), WindowsError> {
    let matches = sps.chroma_format_idc == 1
        && !sps.separate_colour_plane
        && sps.bit_depth_luma == 8
        && sps.bit_depth_chroma == 8;
    if matches {
        Ok(())
    } else {
        Err(WindowsError::Unsupported(
            "an H.264 stream other than 8-bit 4:2:0",
        ))
    }
}

fn geometry(sps: &Sps) -> Result<Geometry, WindowsError> {
    let references = usize::try_from(sps.max_num_ref_frames).map_err(|_| WindowsError::Bitstream)?;
    Ok(Geometry {
        coded: sps.coded,
        visible: sps.visible,
        slots: references + 1 + PRESENTATION_SLACK,
    })
}

#[cfg(test)]
mod tests {
    use openremote_media::{Codec, Size, bitstream::RECORDED};

    use super::*;
    use crate::viewer::decode::{
        dxva::UNUSED_ENTRY,
        h264::{
            build::{self, FULL_HD, IDR, PLAIN, PpsShape, SliceShape, SpsShape, access_unit, predicted},
            dxva::H264PictureParameters,
        },
    };

    const INTRA_BIT: u16 = 1 << 15;

    fn keyframe(sps: SpsShape, slices: &[SliceShape<'_>]) -> Vec<u8> {
        let mut nals = vec![build::sps(sps), build::pps(slices[0].pps)];
        nals.extend(slices.iter().map(build::slice));
        access_unit(&nals)
    }

    fn picture(shape: &SliceShape<'_>) -> Vec<u8> {
        access_unit(&[build::slice(shape)])
    }

    fn parameters(job: &Job) -> H264PictureParameters {
        match job.arguments {
            Arguments::H264 { picture, .. } => picture,
            _ => panic!("not an H.264 job"),
        }
    }

    fn started() -> H264Stream {
        let mut stream = H264Stream::new();
        stream.decode(&keyframe(FULL_HD, &[IDR])).unwrap().unwrap();
        stream
    }

    #[test]
    fn the_recorded_keyframe_becomes_an_intra_picture_in_the_first_slot() {
        let recorded = RECORDED.iter().find(|frame| frame.codec == Codec::H264).unwrap();
        let job = H264Stream::new().decode(recorded.annexb).unwrap().unwrap();
        let picture = parameters(&job);
        assert_eq!((job.target, job.references.clone()), (0, Vec::new()));
        assert_eq!({ picture.bit_fields } & INTRA_BIT, INTRA_BIT);
        assert_eq!({ picture.reserved16_bits }, 3);
        assert_eq!({ picture.used_for_reference_flags }, 0);
        assert_eq!(job.bitstream.bytes().len() % 128, 0);
    }

    #[test]
    fn a_keyframe_sets_the_geometry_from_its_sequence() {
        let job = H264Stream::new()
            .decode(&keyframe(FULL_HD, &[IDR]))
            .unwrap()
            .unwrap();
        assert_eq!(job.geometry.coded, Size::new(1920, 1088));
        assert_eq!(job.geometry.visible, Size::new(1920, 1080));
        assert_eq!(job.geometry.slots, 5);
        assert_eq!({ parameters(&job).curr_pic }, 0);
    }

    #[test]
    fn parameter_sets_alone_produce_no_picture() {
        let parameter_sets = access_unit(&[build::sps(FULL_HD), build::pps(PLAIN)]);
        assert_eq!(H264Stream::new().decode(&parameter_sets), Ok(None));
    }

    #[test]
    fn a_predicted_picture_before_any_idr_is_a_bitstream_error() {
        let mut stream = H264Stream::new();
        stream
            .decode(&access_unit(&[build::sps(FULL_HD), build::pps(PLAIN)]))
            .unwrap();
        assert_eq!(
            stream.decode(&picture(&predicted(1, 2))),
            Err(WindowsError::Bitstream)
        );
    }

    #[test]
    fn a_predicted_picture_references_the_idr_slot() {
        let mut stream = started();
        let job = stream.decode(&picture(&predicted(1, 2))).unwrap().unwrap();
        let parameters = parameters(&job);
        assert_eq!((job.target, job.references.clone()), (1, vec![0]));
        assert_eq!({ parameters.curr_pic }, 1);
        assert_eq!(parameters.ref_frame_list[..2], [0, UNUSED_ENTRY]);
        assert_eq!({ parameters.used_for_reference_flags }, 0b11);
        assert_eq!({ parameters.frame_num }, 1);
        assert_eq!({ parameters.curr_field_order_cnt }, [2, 2]);
        assert_eq!({ parameters.bit_fields } & INTRA_BIT, 0);
    }

    #[test]
    fn non_reference_pictures_are_decoded_but_never_referenced() {
        let mut stream = started();
        let skipped = SliceShape {
            ref_idc: 0,
            ..predicted(1, 2)
        };
        assert_eq!(stream.decode(&picture(&skipped)).unwrap().unwrap().target, 1);
        let job = stream.decode(&picture(&predicted(1, 4))).unwrap().unwrap();
        assert_eq!((job.target, job.references), (2, vec![0]));
    }

    #[test]
    fn the_sliding_window_frees_old_slots_for_reuse() {
        let mut stream = started();
        let targets: Vec<usize> = (1..6)
            .map(|frame_num| {
                stream
                    .decode(&picture(&predicted(frame_num, frame_num * 2)))
                    .unwrap()
                    .unwrap()
                    .target
            })
            .collect();
        assert_eq!(targets, vec![1, 2, 3, 4, 0]);
    }

    #[test]
    fn every_slice_of_a_picture_lands_in_one_job() {
        let job = H264Stream::new()
            .decode(&keyframe(FULL_HD, &[IDR, IDR]))
            .unwrap()
            .unwrap();
        assert_eq!(job.bitstream.slices().len(), 2);
    }

    #[test]
    fn redundant_slices_are_dropped() {
        let pps = PpsShape {
            redundant_pic_cnt_present: true,
            ..PLAIN
        };
        let primary = SliceShape { pps, ..IDR };
        let redundant = SliceShape {
            redundant_pic_cnt: 1,
            ..primary
        };
        let job = H264Stream::new()
            .decode(&keyframe(FULL_HD, &[primary, redundant]))
            .unwrap()
            .unwrap();
        assert_eq!(job.bitstream.slices().len(), 1);
    }

    #[test]
    fn slices_that_disagree_about_their_picture_are_bitstream_errors() {
        let mut stream = started();
        let stream_of_two = access_unit(&[build::slice(&predicted(1, 2)), build::slice(&predicted(2, 2))]);
        assert_eq!(stream.decode(&stream_of_two), Err(WindowsError::Bitstream));
    }

    #[test]
    fn the_end_of_a_sequence_requires_a_new_idr() {
        let mut stream = H264Stream::new();
        let mut first = keyframe(FULL_HD, &[IDR]);
        first.extend(access_unit(&[vec![0x0b]]));
        stream.decode(&first).unwrap().unwrap();
        assert_eq!(
            stream.decode(&picture(&predicted(1, 2))),
            Err(WindowsError::Bitstream)
        );
        assert!(stream.decode(&picture(&IDR)).unwrap().is_some());
    }

    #[test]
    fn the_geometry_changes_only_at_an_idr() {
        let mut stream = started();
        let smaller = SpsShape {
            width_in_mbs: 80,
            height_in_mbs: 45,
            crop_bottom: 0,
            ..FULL_HD
        };
        let resized = access_unit(&[
            build::sps(smaller),
            build::pps(PLAIN),
            build::slice(&predicted(1, 2)),
        ]);
        assert_eq!(stream.decode(&resized), Err(WindowsError::Bitstream));
        let job = stream.decode(&keyframe(smaller, &[IDR])).unwrap().unwrap();
        assert_eq!((job.geometry.visible, job.target), (Size::new(1280, 720), 0));
    }

    #[test]
    fn formats_other_than_8bit_420_are_unsupported() {
        let full_chroma = SpsShape {
            chroma_format_idc: 3,
            ..FULL_HD
        };
        assert_eq!(
            H264Stream::new().decode(&keyframe(full_chroma, &[IDR])),
            Err(WindowsError::Unsupported(
                "an H.264 stream other than 8-bit 4:2:0"
            ))
        );
    }

    #[test]
    fn data_partitions_are_unsupported() {
        let partitioned = access_unit(&[build::sps(FULL_HD), build::pps(PLAIN), vec![0x42, 0x80]]);
        assert_eq!(
            H264Stream::new().decode(&partitioned),
            Err(WindowsError::Unsupported("H.264 data partitioning"))
        );
    }
}
