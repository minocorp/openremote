use crate::headers::LOG2_MAX_FRAME_NUM;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Slot {
    pub(super) idr: bool,
    pub(super) index: u32,
    pub(super) idr_pic_id: u16,
}

impl Slot {
    pub(super) fn frame_num(self) -> u16 {
        u16::try_from(self.index % (1 << LOG2_MAX_FRAME_NUM)).unwrap_or(0)
    }

    pub(super) fn previous(self) -> Option<Self> {
        (!self.idr).then(|| Self {
            idr: self.index == 1,
            index: self.index - 1,
            idr_pic_id: self.idr_pic_id,
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct Gop {
    since_idr: Option<u32>,
    idr_count: u16,
}

impl Gop {
    pub(super) fn next(&mut self, keyframe: bool) -> Slot {
        match self.since_idr {
            Some(last) if !keyframe => {
                let index = last.wrapping_add(1);
                self.since_idr = Some(index);
                Slot {
                    idr: false,
                    index,
                    idr_pic_id: self.idr_count.wrapping_sub(1),
                }
            }
            _ => {
                let idr_pic_id = self.idr_count;
                self.idr_count = self.idr_count.wrapping_add(1);
                self.since_idr = Some(0);
                Slot {
                    idr: true,
                    index: 0,
                    idr_pic_id,
                }
            }
        }
    }

    pub(super) fn require_idr(&mut self) {
        self.since_idr = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_frame_is_always_an_idr_even_when_not_asked() {
        let mut gop = Gop::default();
        let first = gop.next(false);
        assert!(first.idr);
        assert_eq!(first.index, 0);
    }

    #[test]
    fn frames_after_an_idr_count_up_until_the_next_requested_idr() {
        let mut gop = Gop::default();
        gop.next(true);
        let indices: Vec<u32> = (0..3).map(|_| gop.next(false).index).collect();
        assert_eq!(indices, vec![1, 2, 3]);
        let again = gop.next(true);
        assert!(again.idr);
        assert_eq!(again.index, 0);
    }

    #[test]
    fn consecutive_idrs_carry_different_ids() {
        let mut gop = Gop::default();
        let first = gop.next(true);
        let second = gop.next(true);
        assert_ne!(first.idr_pic_id, second.idr_pic_id);
        assert_eq!(gop.next(false).idr_pic_id, second.idr_pic_id);
    }

    #[test]
    fn a_failed_frame_forces_the_next_one_to_be_an_idr() {
        let mut gop = Gop::default();
        gop.next(true);
        gop.next(false);
        gop.require_idr();
        assert!(gop.next(false).idr);
    }

    #[test]
    fn the_frame_number_wraps_at_the_width_the_sequence_header_declares() {
        let slot = Slot {
            idr: false,
            index: (1 << LOG2_MAX_FRAME_NUM) + 5,
            idr_pic_id: 0,
        };
        assert_eq!(slot.frame_num(), 5);
    }

    #[test]
    fn the_previous_slot_is_the_reference_and_an_idr_has_none() {
        let mut gop = Gop::default();
        let idr = gop.next(true);
        assert_eq!(idr.previous(), None);
        let first = gop.next(false);
        assert_eq!(
            first.previous().map(|slot| (slot.idr, slot.index)),
            Some((true, 0))
        );
        let second = gop.next(false);
        assert_eq!(
            second.previous().map(|slot| (slot.idr, slot.index)),
            Some((false, 1))
        );
    }
}
