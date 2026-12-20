use super::{
    params::Sps,
    poc::{Counts, PocInput, PocState},
    slice::{Marking, Mmco, SliceHeader},
};
use crate::error::WindowsError;

const MAX_FRAMES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReferenceFrame {
    pub(crate) slot: Option<usize>,
    pub(crate) frame_num: u32,
    pub(crate) top: i32,
    pub(crate) bottom: i32,
    pub(crate) long_term: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Dpb {
    frames: Vec<ReferenceFrame>,
    max_long_term: Option<u32>,
    prev_ref_frame_num: u32,
    poc: PocState,
    started: bool,
}

pub(crate) fn poc_input(header: &SliceHeader) -> PocInput {
    PocInput {
        idr: header.nal.is_idr(),
        reference: header.nal.is_reference(),
        frame_num: header.frame_num,
        lsb: header.poc_lsb,
        delta_bottom: header.delta_poc_bottom,
        delta: header.delta_poc,
    }
}

fn frame_num_wrap(frame_num: u32, current: u32, max_frame_num: u32) -> i64 {
    if frame_num > current {
        i64::from(frame_num) - i64::from(max_frame_num)
    } else {
        i64::from(frame_num)
    }
}

impl Dpb {
    pub(crate) fn frames(&self) -> &[ReferenceFrame] {
        &self.frames
    }

    pub(crate) fn slots(&self) -> Vec<usize> {
        self.frames.iter().filter_map(|frame| frame.slot).collect()
    }

    pub(crate) fn restart(&mut self) {
        self.started = false;
    }

    pub(crate) fn begin(&mut self, sps: &Sps, header: &SliceHeader) -> Result<Counts, WindowsError> {
        if header.nal.is_idr() {
            self.frames.clear();
            self.prev_ref_frame_num = 0;
            self.started = true;
        } else if self.started {
            self.fill_gap(sps, header.frame_num)?;
        } else {
            return Err(WindowsError::Bitstream);
        }
        self.poc
            .derive(&sps.poc, sps.max_frame_num(), &poc_input(header))
            .ok_or(WindowsError::Bitstream)
    }

    pub(crate) fn finish(
        &mut self,
        sps: &Sps,
        header: &SliceHeader,
        counts: Counts,
        slot: usize,
    ) -> Result<(), WindowsError> {
        let input = poc_input(header);
        if !header.nal.is_reference() {
            self.poc.advance(&input, counts, false);
            return Ok(());
        }
        let mut current = ReferenceFrame {
            slot: Some(slot),
            frame_num: header.frame_num,
            top: counts.top,
            bottom: counts.bottom,
            long_term: None,
        };
        let mut reset = false;
        match header.marking.as_ref().ok_or(WindowsError::Bitstream)? {
            Marking::Idr { long_term } => {
                self.frames.clear();
                self.max_long_term = long_term.then_some(0);
                current.long_term = self.max_long_term;
            }
            Marking::SlidingWindow => self.slide(sps, header.frame_num)?,
            Marking::Adaptive(operations) => {
                for &operation in operations {
                    reset |= self.apply(sps, operation, &mut current);
                }
            }
        }
        if reset {
            let lowest = current.top.min(current.bottom);
            current.top -= lowest;
            current.bottom -= lowest;
            current.frame_num = 0;
        }
        self.frames.push(current);
        if self.frames.len() > MAX_FRAMES {
            return Err(WindowsError::Bitstream);
        }
        self.prev_ref_frame_num = current.frame_num;
        self.poc.advance(&input, counts, reset);
        Ok(())
    }

    fn fill_gap(&mut self, sps: &Sps, frame_num: u32) -> Result<(), WindowsError> {
        let max = sps.max_frame_num();
        let expected = (self.prev_ref_frame_num + 1) % max;
        if frame_num == self.prev_ref_frame_num || frame_num == expected {
            return Ok(());
        }
        let missing = (frame_num + max - expected) % max;
        let kept = missing.min(sps.max_num_ref_frames.max(1));
        for step in missing - kept..missing {
            let skipped = (expected + step) % max;
            self.slide(sps, skipped)?;
            self.frames.push(ReferenceFrame {
                slot: None,
                frame_num: skipped,
                top: 0,
                bottom: 0,
                long_term: None,
            });
            self.poc.skip_frame(skipped, max);
            self.prev_ref_frame_num = skipped;
        }
        Ok(())
    }

    fn slide(&mut self, sps: &Sps, current: u32) -> Result<(), WindowsError> {
        let capacity = usize::try_from(sps.max_num_ref_frames.max(1)).map_err(|_| WindowsError::Bitstream)?;
        while self.frames.len() >= capacity {
            let oldest = self
                .frames
                .iter()
                .enumerate()
                .filter(|(_, frame)| frame.long_term.is_none())
                .min_by_key(|(_, frame)| frame_num_wrap(frame.frame_num, current, sps.max_frame_num()))
                .map(|(index, _)| index)
                .ok_or(WindowsError::Bitstream)?;
            self.frames.remove(oldest);
        }
        Ok(())
    }

    fn apply(&mut self, sps: &Sps, operation: Mmco, current: &mut ReferenceFrame) -> bool {
        let max = sps.max_frame_num();
        let now = current.frame_num;
        let short_term = |frames: &[ReferenceFrame], difference: u32| {
            let pic_num = i64::from(now) - i64::from(difference) - 1;
            frames.iter().position(|frame| {
                frame.long_term.is_none() && frame_num_wrap(frame.frame_num, now, max) == pic_num
            })
        };
        match operation {
            Mmco::ForgetShort { difference } => {
                if let Some(index) = short_term(&self.frames, difference) {
                    self.frames.remove(index);
                }
            }
            Mmco::ForgetLong { long_term_pic_num } => {
                self.frames
                    .retain(|frame| frame.long_term != Some(long_term_pic_num));
            }
            Mmco::ShortToLong { difference, index } => {
                if let Some(position) = short_term(&self.frames, difference) {
                    let mut frame = self.frames.remove(position);
                    self.frames.retain(|other| other.long_term != Some(index));
                    frame.long_term = Some(index);
                    self.frames.push(frame);
                }
            }
            Mmco::LimitLong { max_plus1 } => {
                let limit = max_plus1.checked_sub(1);
                self.max_long_term = limit;
                self.frames.retain(|frame| {
                    frame
                        .long_term
                        .is_none_or(|index| limit.is_some_and(|limit| index <= limit))
                });
            }
            Mmco::ForgetAll => {
                self.frames.clear();
                self.max_long_term = None;
                return true;
            }
            Mmco::CurrentToLong { index } => {
                self.frames.retain(|frame| frame.long_term != Some(index));
                current.long_term = Some(index);
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::Size;

    use super::*;
    use crate::viewer::decode::h264::{params::PocType, slice::NalHeader};

    fn sps(max_num_ref_frames: u32) -> Sps {
        Sps {
            id: 0,
            level_idc: 31,
            chroma_format_idc: 1,
            separate_colour_plane: false,
            bit_depth_luma: 8,
            bit_depth_chroma: 8,
            scaling: None,
            log2_max_frame_num: 4,
            poc: PocType::Frames,
            max_num_ref_frames,
            width_in_mbs: 4,
            height_in_map_units: 4,
            frame_mbs_only: true,
            direct_8x8_inference: true,
            coded: Size::new(64, 64),
            visible: Size::new(64, 64),
        }
    }

    fn slice(kind: u8, ref_idc: u8, frame_num: u32, marking: Option<Marking>) -> SliceHeader {
        SliceHeader {
            nal: NalHeader { ref_idc, kind },
            intra: kind == 5,
            pps_id: 0,
            frame_num,
            poc_lsb: 0,
            delta_poc_bottom: 0,
            delta_poc: [0; 2],
            redundant: false,
            marking,
        }
    }

    fn idr() -> SliceHeader {
        slice(5, 3, 0, Some(Marking::Idr { long_term: false }))
    }

    fn p(frame_num: u32) -> SliceHeader {
        slice(1, 2, frame_num, Some(Marking::SlidingWindow))
    }

    fn decode(dpb: &mut Dpb, sps: &Sps, header: &SliceHeader, slot: usize) -> Counts {
        let counts = dpb.begin(sps, header).unwrap();
        dpb.finish(sps, header, counts, slot).unwrap();
        counts
    }

    fn frame_nums(dpb: &Dpb) -> Vec<(u32, Option<u32>)> {
        dpb.frames()
            .iter()
            .map(|frame| (frame.frame_num, frame.long_term))
            .collect()
    }

    #[test]
    fn decoding_must_start_at_an_idr_picture() {
        let mut dpb = Dpb::default();
        assert_eq!(dpb.begin(&sps(2), &p(1)), Err(WindowsError::Bitstream));
        dpb.begin(&sps(2), &idr()).unwrap();
    }

    #[test]
    fn the_sliding_window_drops_the_oldest_short_term_frame() {
        let sps = sps(2);
        let mut dpb = Dpb::default();
        decode(&mut dpb, &sps, &idr(), 0);
        decode(&mut dpb, &sps, &p(1), 1);
        decode(&mut dpb, &sps, &p(2), 2);
        assert_eq!(frame_nums(&dpb), vec![(1, None), (2, None)]);
        assert_eq!(dpb.slots(), vec![1, 2]);
    }

    #[test]
    fn the_sliding_window_respects_frame_number_wrapping() {
        let sps = sps(2);
        let mut dpb = Dpb::default();
        decode(&mut dpb, &sps, &idr(), 0);
        for frame_num in 1..16 {
            decode(
                &mut dpb,
                &sps,
                &p(frame_num),
                usize::try_from(frame_num % 3).unwrap(),
            );
        }
        decode(&mut dpb, &sps, &p(0), 0);
        assert_eq!(frame_nums(&dpb), vec![(15, None), (0, None)]);
    }

    #[test]
    fn non_reference_pictures_never_enter_the_buffer() {
        let sps = sps(2);
        let mut dpb = Dpb::default();
        decode(&mut dpb, &sps, &idr(), 0);
        decode(&mut dpb, &sps, &slice(1, 0, 1, None), 1);
        assert_eq!(dpb.slots(), vec![0]);
    }

    #[test]
    fn gaps_in_frame_numbers_become_non_existing_frames() {
        let sps = sps(3);
        let mut dpb = Dpb::default();
        decode(&mut dpb, &sps, &idr(), 0);
        decode(&mut dpb, &sps, &p(3), 1);
        let frames = dpb.frames();
        assert_eq!(
            frames.iter().map(|frame| frame.frame_num).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(
            frames.iter().map(|frame| frame.slot).collect::<Vec<_>>(),
            vec![None, None, Some(1)]
        );
    }

    #[test]
    fn long_gaps_keep_only_as_many_frames_as_the_buffer_holds() {
        let sps = sps(2);
        let mut dpb = Dpb::default();
        decode(&mut dpb, &sps, &idr(), 0);
        decode(&mut dpb, &sps, &p(9), 1);
        assert_eq!(frame_nums(&dpb), vec![(8, None), (9, None)]);
    }

    #[test]
    fn an_idr_marked_long_term_starts_the_long_term_list() {
        let sps = sps(2);
        let mut dpb = Dpb::default();
        decode(
            &mut dpb,
            &sps,
            &slice(5, 3, 0, Some(Marking::Idr { long_term: true })),
            0,
        );
        decode(&mut dpb, &sps, &p(1), 1);
        decode(&mut dpb, &sps, &p(2), 2);
        assert_eq!(frame_nums(&dpb), vec![(0, Some(0)), (2, None)]);
    }

    #[test]
    fn adaptive_marking_moves_frames_between_short_and_long_term() {
        let sps = sps(4);
        let mut dpb = Dpb::default();
        decode(&mut dpb, &sps, &idr(), 0);
        decode(&mut dpb, &sps, &p(1), 1);
        let promote = Marking::Adaptive(vec![
            Mmco::LimitLong { max_plus1: 2 },
            Mmco::ShortToLong {
                difference: 1,
                index: 1,
            },
            Mmco::CurrentToLong { index: 0 },
        ]);
        decode(&mut dpb, &sps, &slice(1, 2, 2, Some(promote)), 2);
        assert_eq!(frame_nums(&dpb), vec![(1, None), (0, Some(1)), (2, Some(0))]);
        let forget = Marking::Adaptive(vec![
            Mmco::ForgetShort { difference: 1 },
            Mmco::ForgetLong { long_term_pic_num: 1 },
        ]);
        decode(&mut dpb, &sps, &slice(1, 2, 3, Some(forget)), 3);
        assert_eq!(frame_nums(&dpb), vec![(2, Some(0)), (3, None)]);
        decode(
            &mut dpb,
            &sps,
            &slice(
                1,
                2,
                4,
                Some(Marking::Adaptive(vec![Mmco::LimitLong { max_plus1: 0 }])),
            ),
            1,
        );
        assert_eq!(frame_nums(&dpb), vec![(3, None), (4, None)]);
    }

    #[test]
    fn forgetting_everything_resets_the_current_frame_number_and_counts() {
        let sps = sps(4);
        let mut dpb = Dpb::default();
        decode(&mut dpb, &sps, &idr(), 0);
        decode(&mut dpb, &sps, &p(1), 1);
        let counts = decode(
            &mut dpb,
            &sps,
            &slice(1, 2, 2, Some(Marking::Adaptive(vec![Mmco::ForgetAll]))),
            2,
        );
        assert_eq!(counts.top, 4);
        assert_eq!(
            dpb.frames(),
            &[ReferenceFrame {
                slot: Some(2),
                frame_num: 0,
                top: 0,
                bottom: 0,
                long_term: None
            }]
        );
        let next = decode(&mut dpb, &sps, &p(1), 3);
        assert_eq!(next.top, 2);
    }
}
