use super::params::PocType;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PocInput {
    pub(crate) idr: bool,
    pub(crate) reference: bool,
    pub(crate) frame_num: u32,
    pub(crate) lsb: u32,
    pub(crate) delta_bottom: i32,
    pub(crate) delta: [i32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) top: i32,
    pub(crate) bottom: i32,
    msb: i64,
    frame_num_offset: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PocState {
    msb: i64,
    lsb: i64,
    frame_num_offset: i64,
    frame_num: u32,
}

impl PocState {
    pub(crate) fn derive(&self, poc: &PocType, max_frame_num: u32, input: &PocInput) -> Option<Counts> {
        let frame_num_offset = self.offset_for(max_frame_num, input);
        let (msb, top, bottom) = match poc {
            PocType::Lsb { log2_max_lsb } => self.lsb_counts(*log2_max_lsb, input),
            PocType::Deltas {
                offset_for_non_ref_pic,
                offset_for_top_to_bottom_field,
                offsets_for_ref_frame,
                ..
            } => {
                let expected = expected_count(
                    frame_num_offset,
                    input,
                    offsets_for_ref_frame,
                    *offset_for_non_ref_pic,
                );
                let top = expected + i64::from(input.delta[0]);
                let bottom = top + i64::from(*offset_for_top_to_bottom_field) + i64::from(input.delta[1]);
                (0, top, bottom)
            }
            PocType::Frames => {
                let doubled = 2 * (frame_num_offset + i64::from(input.frame_num));
                let count = if input.idr {
                    0
                } else if input.reference {
                    doubled
                } else {
                    doubled - 1
                };
                (0, count, count)
            }
        };
        Some(Counts {
            top: i32::try_from(top).ok()?,
            bottom: i32::try_from(bottom).ok()?,
            msb,
            frame_num_offset,
        })
    }

    pub(crate) fn advance(&mut self, input: &PocInput, counts: Counts, reset: bool) {
        if input.reference {
            let top = i64::from(counts.top);
            let lowest = top.min(i64::from(counts.bottom));
            (self.msb, self.lsb) = if reset {
                (0, top - lowest)
            } else {
                (counts.msb, i64::from(input.lsb))
            };
        }
        self.frame_num_offset = if reset { 0 } else { counts.frame_num_offset };
        self.frame_num = if reset { 0 } else { input.frame_num };
    }

    pub(crate) fn skip_frame(&mut self, frame_num: u32, max_frame_num: u32) {
        let input = PocInput {
            reference: true,
            frame_num,
            ..PocInput::default()
        };
        self.frame_num_offset = self.offset_for(max_frame_num, &input);
        self.frame_num = frame_num;
    }

    fn offset_for(&self, max_frame_num: u32, input: &PocInput) -> i64 {
        if input.idr {
            0
        } else if self.frame_num > input.frame_num {
            self.frame_num_offset + i64::from(max_frame_num)
        } else {
            self.frame_num_offset
        }
    }

    fn lsb_counts(&self, log2_max_lsb: u32, input: &PocInput) -> (i64, i64, i64) {
        let (base_msb, last_lsb) = if input.idr { (0, 0) } else { (self.msb, self.lsb) };
        let max = 1_i64 << log2_max_lsb;
        let lsb = i64::from(input.lsb);
        let msb = if lsb < last_lsb && last_lsb - lsb >= max / 2 {
            base_msb + max
        } else if lsb > last_lsb && lsb - last_lsb > max / 2 {
            base_msb - max
        } else {
            base_msb
        };
        let top = msb + lsb;
        (msb, top, top + i64::from(input.delta_bottom))
    }
}

fn expected_count(
    frame_num_offset: i64,
    input: &PocInput,
    offsets: &[i32],
    non_reference_offset: i32,
) -> i64 {
    let cycle = i64::try_from(offsets.len()).unwrap_or(0);
    let mut absolute = if cycle == 0 {
        0
    } else {
        frame_num_offset + i64::from(input.frame_num)
    };
    if !input.reference && absolute > 0 {
        absolute -= 1;
    }
    let mut expected = 0;
    if absolute > 0 {
        let per_cycle: i64 = offsets.iter().copied().map(i64::from).sum();
        let within = usize::try_from((absolute - 1) % cycle).unwrap_or(0);
        let partial: i64 = offsets[..=within].iter().copied().map(i64::from).sum();
        expected = (absolute - 1) / cycle * per_cycle + partial;
    }
    if !input.reference {
        expected += i64::from(non_reference_offset);
    }
    expected
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(idr: bool, reference: bool, frame_num: u32, lsb: u32) -> PocInput {
        PocInput {
            idr,
            reference,
            frame_num,
            lsb,
            ..PocInput::default()
        }
    }

    fn run(poc: &PocType, max_frame_num: u32, pictures: &[PocInput]) -> Vec<(i32, i32)> {
        let mut state = PocState::default();
        pictures
            .iter()
            .map(|input| {
                let counts = state.derive(poc, max_frame_num, input).unwrap();
                state.advance(input, counts, false);
                (counts.top, counts.bottom)
            })
            .collect()
    }

    #[test]
    fn lsb_counts_wrap_with_the_previous_reference_picture() {
        let poc = PocType::Lsb { log2_max_lsb: 4 };
        let pictures = [
            picture(true, true, 0, 0),
            picture(false, true, 1, 6),
            picture(false, true, 2, 12),
            picture(false, true, 3, 2),
            picture(false, false, 4, 8),
            picture(false, true, 4, 6),
        ];
        let tops: Vec<i32> = run(&poc, 16, &pictures).into_iter().map(|(top, _)| top).collect();
        assert_eq!(tops, vec![0, 6, 12, 18, 24, 22]);
    }

    #[test]
    fn bottom_fields_add_their_delta_to_lsb_counts() {
        let poc = PocType::Lsb { log2_max_lsb: 8 };
        let input = PocInput {
            delta_bottom: 1,
            ..picture(true, true, 0, 4)
        };
        assert_eq!(run(&poc, 16, &[input]), vec![(4, 5)]);
    }

    #[test]
    fn frame_counts_double_the_frame_number_and_wrap_with_it() {
        let pictures = [
            picture(true, true, 0, 0),
            picture(false, true, 1, 0),
            picture(false, false, 2, 0),
            picture(false, true, 3, 0),
            picture(false, true, 0, 0),
        ];
        assert_eq!(
            run(&PocType::Frames, 4, &pictures),
            vec![(0, 0), (2, 2), (3, 3), (6, 6), (8, 8)]
        );
    }

    #[test]
    fn delta_counts_follow_the_reference_frame_cycle() {
        let poc = PocType::Deltas {
            always_zero: true,
            offset_for_non_ref_pic: -1,
            offset_for_top_to_bottom_field: 0,
            offsets_for_ref_frame: vec![2, 4],
        };
        let pictures = [
            picture(true, true, 0, 0),
            picture(false, true, 1, 0),
            picture(false, true, 2, 0),
            picture(false, true, 3, 0),
            picture(false, false, 4, 0),
        ];
        assert_eq!(
            run(&poc, 16, &pictures),
            vec![(0, 0), (2, 2), (6, 6), (8, 8), (7, 7)]
        );
    }

    #[test]
    fn a_reset_makes_the_next_picture_count_from_the_adjusted_top() {
        let poc = PocType::Lsb { log2_max_lsb: 4 };
        let mut state = PocState::default();
        let first = picture(true, true, 0, 0);
        let counts = state.derive(&poc, 16, &first).unwrap();
        state.advance(&first, counts, false);
        let resetting = picture(false, true, 1, 6);
        let counts = state.derive(&poc, 16, &resetting).unwrap();
        assert_eq!(counts.top, 6);
        let mut kept = state;
        kept.advance(&resetting, counts, false);
        state.advance(&resetting, counts, true);
        let next = picture(false, true, 1, 14);
        assert_eq!(kept.derive(&poc, 16, &next).unwrap().top, 14);
        assert_eq!(state.derive(&poc, 16, &next).unwrap().top, -2);
    }

    #[test]
    fn skipped_frames_advance_the_frame_number_offset() {
        let mut state = PocState::default();
        let first = picture(true, true, 0, 0);
        let counts = state.derive(&PocType::Frames, 4, &first).unwrap();
        state.advance(&first, counts, false);
        state.skip_frame(3, 4);
        state.skip_frame(0, 4);
        let next = picture(false, true, 1, 0);
        assert_eq!(state.derive(&PocType::Frames, 4, &next).unwrap().top, 10);
    }
}
