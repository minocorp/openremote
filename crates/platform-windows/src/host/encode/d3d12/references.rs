use crate::host::encode::ltr::{FramePlan, LTR_SLOTS, Reference};

pub(crate) const LOG2_MAX_ORDER: u8 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Picture {
    pub(crate) buffer: usize,
    pub(crate) order: u32,
    pub(crate) long_term: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) keyframe: bool,
    pub(crate) order: u32,
    pub(crate) buffer: usize,
    pub(crate) pictures: Vec<Picture>,
    pub(crate) reference: Option<usize>,
    pub(crate) mark: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dpb {
    pictures: Vec<Picture>,
    long_term: bool,
}

impl Dpb {
    pub(crate) const fn new(long_term: bool) -> Self {
        Self {
            pictures: Vec::new(),
            long_term,
        }
    }

    pub(crate) const fn references(long_term: bool) -> usize {
        if long_term { LTR_SLOTS + 1 } else { 1 }
    }

    pub(crate) const fn buffers(long_term: bool) -> usize {
        Self::references(long_term) + 1
    }

    pub(crate) fn step(&self, plan: FramePlan) -> Step {
        let mark = if self.long_term { plan.mark } else { None };
        let pictures: Vec<Picture> = match plan.reference {
            Reference::Previous => self.pictures.clone(),
            Reference::LongTerm(_) => self
                .pictures
                .iter()
                .filter(|picture| picture.long_term.is_some())
                .copied()
                .collect(),
        };
        let reference = match plan.reference {
            Reference::Previous => pictures.len().checked_sub(1),
            Reference::LongTerm(slot) => pictures
                .iter()
                .position(|picture| picture.long_term == Some(slot)),
        };
        match (plan.keyframe, reference, self.pictures.last()) {
            (false, Some(reference), Some(newest)) => Step {
                keyframe: false,
                order: newest.order.wrapping_add(1),
                buffer: free_buffer(&pictures, Self::buffers(self.long_term)),
                pictures,
                reference: Some(reference),
                mark,
            },
            _ => Step {
                keyframe: true,
                order: 0,
                buffer: 0,
                pictures: Vec::new(),
                reference: None,
                mark,
            },
        }
    }

    pub(crate) fn finish(&mut self, step: &Step) {
        let mut kept: Vec<Picture> = step
            .pictures
            .iter()
            .filter(|picture| picture.long_term.is_some() && picture.long_term != step.mark)
            .copied()
            .collect();
        kept.push(Picture {
            buffer: step.buffer,
            order: step.order,
            long_term: step.mark,
        });
        self.pictures = kept;
    }

    pub(crate) fn clear(&mut self) {
        self.pictures.clear();
    }
}

pub(crate) const fn h264_frame_num(order: u32) -> u32 {
    order % (1 << LOG2_MAX_ORDER)
}

pub(crate) const fn h264_picture_order(order: u32) -> u32 {
    order.wrapping_mul(2)
}

fn free_buffer(pictures: &[Picture], buffers: usize) -> usize {
    (0..buffers)
        .find(|buffer| pictures.iter().all(|picture| picture.buffer != *buffer))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::encode::ltr::LtrSchedule;

    const PREVIOUS: FramePlan = FramePlan {
        keyframe: false,
        reference: Reference::Previous,
        mark: None,
    };

    const KEYFRAME: FramePlan = FramePlan {
        keyframe: true,
        ..PREVIOUS
    };

    fn run(dpb: &mut Dpb, plan: FramePlan) -> Step {
        let step = dpb.step(plan);
        dpb.finish(&step);
        step
    }

    #[test]
    fn h264_frame_numbers_wrap_at_the_signalled_maximum_and_display_order_counts_in_twos() {
        let cases = [
            (0, 0, 0),
            (1, 1, 2),
            (65_535, 65_535, 131_070),
            (65_536, 0, 131_072),
            (70_000, 4_464, 140_000),
        ];
        for (order, frame_num, picture_order) in cases {
            assert_eq!(h264_frame_num(order), frame_num, "{order}");
            assert_eq!(h264_picture_order(order), picture_order, "{order}");
        }
    }

    #[test]
    fn a_keyframe_references_nothing_and_starts_the_order_again() {
        let mut dpb = Dpb::new(true);
        run(&mut dpb, KEYFRAME);
        run(&mut dpb, PREVIOUS);
        let step = run(&mut dpb, KEYFRAME);
        assert_eq!(
            step,
            Step {
                keyframe: true,
                order: 0,
                buffer: 0,
                pictures: Vec::new(),
                reference: None,
                mark: None,
            }
        );
    }

    #[test]
    fn without_long_term_references_two_buffers_alternate_behind_the_previous_frame() {
        let mut dpb = Dpb::new(false);
        let steps: Vec<Step> = [KEYFRAME, PREVIOUS, PREVIOUS, PREVIOUS]
            .into_iter()
            .map(|plan| run(&mut dpb, plan))
            .collect();
        let buffers: Vec<usize> = steps.iter().map(|step| step.buffer).collect();
        assert_eq!(buffers, [0, 1, 0, 1]);
        let orders: Vec<u32> = steps.iter().map(|step| step.order).collect();
        assert_eq!(orders, [0, 1, 2, 3]);
        for (index, step) in steps.iter().enumerate().skip(1) {
            assert_eq!(step.pictures.len(), 1);
            assert_eq!(step.reference, Some(0));
            assert_eq!(step.pictures[0].order, u32::try_from(index - 1).unwrap());
        }
    }

    #[test]
    fn the_first_frame_without_a_keyframe_is_promoted_to_one() {
        let dpb = Dpb::new(true);
        assert!(dpb.step(PREVIOUS).keyframe);
    }

    #[test]
    fn marks_are_ignored_when_long_term_references_are_off() {
        let mut dpb = Dpb::new(false);
        let step = run(
            &mut dpb,
            FramePlan {
                mark: Some(0),
                ..KEYFRAME
            },
        );
        assert_eq!(step.mark, None);
        assert!(
            dpb.step(FramePlan {
                reference: Reference::LongTerm(0),
                ..PREVIOUS
            })
            .keyframe
        );
    }

    #[test]
    fn recovery_references_only_the_long_term_pictures_and_drops_the_short_term_one() {
        let mut dpb = Dpb::new(true);
        run(
            &mut dpb,
            FramePlan {
                mark: Some(0),
                ..KEYFRAME
            },
        );
        run(&mut dpb, PREVIOUS);
        run(
            &mut dpb,
            FramePlan {
                mark: Some(1),
                ..PREVIOUS
            },
        );
        run(&mut dpb, PREVIOUS);
        let recovery = run(
            &mut dpb,
            FramePlan {
                reference: Reference::LongTerm(0),
                ..PREVIOUS
            },
        );
        assert!(!recovery.keyframe);
        assert_eq!(
            recovery.pictures,
            [
                Picture {
                    buffer: 0,
                    order: 0,
                    long_term: Some(0)
                },
                Picture {
                    buffer: 2,
                    order: 2,
                    long_term: Some(1)
                },
            ]
        );
        assert_eq!(recovery.reference, Some(0));
        assert_eq!(recovery.order, 4);
        assert_eq!(recovery.buffer, 1);
    }

    #[test]
    fn marking_a_slot_again_replaces_the_picture_it_held() {
        let mut dpb = Dpb::new(true);
        let marked = |slot| FramePlan {
            mark: Some(slot),
            ..PREVIOUS
        };
        run(
            &mut dpb,
            FramePlan {
                mark: Some(0),
                ..KEYFRAME
            },
        );
        run(&mut dpb, marked(1));
        run(&mut dpb, marked(0));
        let step = dpb.step(PREVIOUS);
        let long_term: Vec<(Option<u8>, u32)> = step
            .pictures
            .iter()
            .map(|picture| (picture.long_term, picture.order))
            .collect();
        assert_eq!(long_term, [(Some(1), 1), (Some(0), 2)]);
        assert_eq!(step.reference, Some(1));
    }

    #[test]
    fn a_missing_long_term_slot_turns_the_frame_into_a_keyframe() {
        let mut dpb = Dpb::new(true);
        run(&mut dpb, KEYFRAME);
        run(&mut dpb, PREVIOUS);
        let step = dpb.step(FramePlan {
            reference: Reference::LongTerm(1),
            ..PREVIOUS
        });
        assert!(step.keyframe);
        assert_eq!(step.pictures, []);
    }

    #[test]
    fn a_cleared_buffer_starts_over_with_a_keyframe() {
        let mut dpb = Dpb::new(true);
        run(&mut dpb, KEYFRAME);
        dpb.clear();
        assert!(dpb.step(PREVIOUS).keyframe);
    }

    #[test]
    fn a_long_schedule_never_writes_over_a_picture_it_still_references() {
        let mut dpb = Dpb::new(true);
        let mut schedule = LtrSchedule::new(true, 3);
        for frame in 0..200_u32 {
            let recover_from = (frame % 17 == 16).then(|| frame.saturating_sub(5));
            let plan = schedule.plan(frame, frame == 0, recover_from);
            let step = run(&mut dpb, plan);
            assert!(step.buffer < Dpb::buffers(true), "frame {frame}");
            assert!(
                step.pictures.iter().all(|picture| picture.buffer != step.buffer),
                "frame {frame}: {step:?}"
            );
            assert!(step.pictures.len() <= Dpb::references(true), "frame {frame}");
            assert_eq!(step.keyframe, step.reference.is_none(), "frame {frame}");
        }
    }
}
