pub(crate) const LTR_SLOTS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reference {
    Previous,
    LongTerm(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FramePlan {
    pub(crate) keyframe: bool,
    pub(crate) reference: Reference,
    pub(crate) mark: Option<u8>,
}

impl FramePlan {
    pub(crate) const fn is_long_term(self) -> bool {
        self.mark.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LtrSchedule {
    enabled: bool,
    interval: u32,
    held: [Option<u32>; LTR_SLOTS],
    next_slot: usize,
    since_mark: u32,
}

impl LtrSchedule {
    pub(crate) fn new(enabled: bool, fps: u32) -> Self {
        Self {
            enabled,
            interval: fps.max(1),
            held: [None; LTR_SLOTS],
            next_slot: 0,
            since_mark: 0,
        }
    }

    pub(crate) fn set_fps(&mut self, fps: u32) {
        self.interval = fps.max(1);
    }

    pub(crate) fn plan(&mut self, frame: u32, keyframe: bool, recover_from: Option<u32>) -> FramePlan {
        if keyframe {
            return self.keyframe(frame);
        }
        if let Some(wanted) = recover_from {
            return match self.slot_holding(wanted) {
                Some(slot) => FramePlan {
                    keyframe: false,
                    reference: Reference::LongTerm(slot),
                    mark: None,
                },
                None => self.keyframe(frame),
            };
        }
        self.since_mark += 1;
        let mark = (self.enabled && self.since_mark >= self.interval).then(|| self.mark(frame));
        FramePlan {
            keyframe: false,
            reference: Reference::Previous,
            mark,
        }
    }

    fn keyframe(&mut self, frame: u32) -> FramePlan {
        self.held = [None; LTR_SLOTS];
        self.next_slot = 0;
        let mark = self.enabled.then(|| self.mark(frame));
        FramePlan {
            keyframe: true,
            reference: Reference::Previous,
            mark,
        }
    }

    fn mark(&mut self, frame: u32) -> u8 {
        let slot = self.next_slot;
        self.held[slot] = Some(frame);
        self.next_slot = (slot + 1) % LTR_SLOTS;
        self.since_mark = 0;
        u8::try_from(slot).unwrap_or_default()
    }

    fn slot_holding(&self, frame: u32) -> Option<u8> {
        self.held
            .iter()
            .position(|held| *held == Some(frame))
            .and_then(|slot| u8::try_from(slot).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREVIOUS: FramePlan = FramePlan {
        keyframe: false,
        reference: Reference::Previous,
        mark: None,
    };

    #[test]
    fn without_ltr_frames_reference_the_previous_one_and_nothing_is_marked() {
        let mut schedule = LtrSchedule::new(false, 2);
        assert_eq!(
            schedule.plan(0, true, None),
            FramePlan {
                keyframe: true,
                ..PREVIOUS
            }
        );
        for frame in 1..10 {
            assert_eq!(schedule.plan(frame, false, None), PREVIOUS);
        }
    }

    #[test]
    fn a_keyframe_is_the_first_long_term_reference() {
        let mut schedule = LtrSchedule::new(true, 60);
        assert_eq!(
            schedule.plan(0, true, None),
            FramePlan {
                keyframe: true,
                reference: Reference::Previous,
                mark: Some(0),
            }
        );
    }

    #[test]
    fn a_long_term_reference_is_marked_once_per_interval_alternating_slots() {
        let mut schedule = LtrSchedule::new(true, 3);
        schedule.plan(0, true, None);
        let marks: Vec<Option<u8>> = (1..=9)
            .map(|frame| schedule.plan(frame, false, None).mark)
            .collect();
        assert_eq!(
            marks,
            [None, None, Some(1), None, None, Some(0), None, None, Some(1)]
        );
    }

    #[test]
    fn recovery_references_the_slot_that_holds_the_acknowledged_frame() {
        let mut schedule = LtrSchedule::new(true, 2);
        schedule.plan(0, true, None);
        schedule.plan(1, false, None);
        schedule.plan(2, false, None);
        assert_eq!(
            schedule.plan(3, false, Some(0)),
            FramePlan {
                reference: Reference::LongTerm(0),
                ..PREVIOUS
            }
        );
        assert_eq!(
            schedule.plan(4, false, Some(2)),
            FramePlan {
                reference: Reference::LongTerm(1),
                ..PREVIOUS
            }
        );
    }

    #[test]
    fn recovering_from_a_frame_no_longer_held_falls_back_to_a_keyframe() {
        let mut schedule = LtrSchedule::new(true, 1);
        schedule.plan(0, true, None);
        schedule.plan(1, false, None);
        schedule.plan(2, false, None);
        let plan = schedule.plan(3, false, Some(0));
        assert!(plan.keyframe);
        assert_eq!(plan.mark, Some(0));
        assert!(schedule.plan(4, false, Some(1)).keyframe);
    }

    #[test]
    fn a_keyframe_forgets_every_long_term_reference() {
        let mut schedule = LtrSchedule::new(true, 1);
        schedule.plan(0, true, None);
        schedule.plan(1, false, None);
        schedule.plan(2, true, None);
        assert!(schedule.plan(3, false, Some(1)).keyframe);
    }

    #[test]
    fn changing_the_frame_rate_stretches_the_marking_interval() {
        let mut schedule = LtrSchedule::new(true, 1);
        schedule.plan(0, true, None);
        schedule.set_fps(4);
        let marked: Vec<bool> = (1..=8)
            .map(|frame| schedule.plan(frame, false, None).is_long_term())
            .collect();
        assert_eq!(marked, [false, false, false, true, false, false, false, true]);
    }
}
