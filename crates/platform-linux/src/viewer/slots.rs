use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Debug)]
pub(crate) struct Slots {
    busy: Vec<Arc<AtomicBool>>,
    next: usize,
}

#[derive(Debug)]
pub(crate) struct Claim {
    index: usize,
    busy: Arc<AtomicBool>,
}

impl Slots {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            busy: (0..count).map(|_| Arc::new(AtomicBool::new(false))).collect(),
            next: 0,
        }
    }

    pub(crate) fn claim(&mut self) -> Option<Claim> {
        let count = self.busy.len();
        let start = self.next;
        let index = (0..count).map(|step| (start + step) % count).find(|&index| {
            self.busy[index]
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        })?;
        self.next = (index + 1) % count;
        Some(Claim {
            index,
            busy: Arc::clone(&self.busy[index]),
        })
    }
}

impl Claim {
    pub(crate) const fn index(&self) -> usize {
        self.index
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_handed_out_in_turn() {
        let mut slots = Slots::new(3);
        let first = slots.claim().unwrap();
        drop(first);
        let second = slots.claim().unwrap();
        assert_eq!(second.index(), 1);
    }

    #[test]
    fn a_ring_with_every_slot_claimed_hands_out_nothing() {
        let mut slots = Slots::new(3);
        let held: Vec<Claim> = (0..3).map(|_| slots.claim().unwrap()).collect();
        assert!(slots.claim().is_none());
        assert_eq!(held.iter().map(Claim::index).collect::<Vec<_>>(), [0, 1, 2]);
    }

    #[test]
    fn a_dropped_claim_frees_its_slot_again() {
        let mut slots = Slots::new(2);
        let first = slots.claim().unwrap();
        let _second = slots.claim().unwrap();
        assert!(slots.claim().is_none());
        drop(first);
        assert_eq!(slots.claim().unwrap().index(), 0);
    }

    #[test]
    fn a_claim_can_be_released_from_another_thread() {
        let mut slots = Slots::new(1);
        let claim = slots.claim().unwrap();
        std::thread::spawn(move || drop(claim)).join().unwrap();
        assert!(slots.claim().is_some());
    }
}
