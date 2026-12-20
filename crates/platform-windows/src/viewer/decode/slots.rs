use std::mem;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SlotPool {
    last_used: Vec<u64>,
    clock: u64,
}

impl SlotPool {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            last_used: vec![0; count],
            clock: 0,
        }
    }

    pub(crate) fn acquire(&mut self, taken: &[usize]) -> Option<usize> {
        let slot = (0..self.last_used.len())
            .filter(|slot| !taken.contains(slot))
            .min_by_key(|&slot| self.last_used[slot])?;
        self.clock += 1;
        self.last_used[slot] = self.clock;
        Some(slot)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Guard<F> {
    Idle,
    HandedOut,
    Waiting(F, u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Guards<F> {
    entries: Vec<Guard<F>>,
}

impl<F: Clone> Guards<F> {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            entries: (0..count).map(|_| Guard::Idle).collect(),
        }
    }

    pub(crate) fn hand_out(&mut self, index: usize) {
        if let Some(entry) = self.entries.get_mut(index) {
            *entry = Guard::HandedOut;
        }
    }

    pub(crate) fn release(&mut self, fence: &F, value: u64) {
        for entry in &mut self.entries {
            if matches!(entry, Guard::HandedOut) {
                *entry = Guard::Waiting(fence.clone(), value);
            }
        }
    }

    pub(crate) fn take(&mut self, index: usize) -> Option<(F, u64)> {
        match mem::replace(self.entries.get_mut(index)?, Guard::Idle) {
            Guard::Waiting(fence, value) => Some((fence, value)),
            Guard::Idle | Guard::HandedOut => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_recently_used_free_slot_is_chosen() {
        let mut pool = SlotPool::new(3);
        assert_eq!(pool.acquire(&[]), Some(0));
        assert_eq!(pool.acquire(&[0]), Some(1));
        assert_eq!(pool.acquire(&[1]), Some(2));
        assert_eq!(pool.acquire(&[2]), Some(0));
        assert_eq!(pool.acquire(&[0]), Some(1));
    }

    #[test]
    fn a_full_pool_has_nothing_to_give() {
        let mut pool = SlotPool::new(2);
        assert_eq!(pool.acquire(&[0, 1]), None);
    }

    #[test]
    fn only_pictures_handed_out_before_a_release_wait_for_its_fence() {
        let mut guards = Guards::new(3);
        guards.hand_out(0);
        guards.hand_out(1);
        guards.release(&"presenter", 7);
        guards.hand_out(2);
        assert_eq!(guards.take(0), Some(("presenter", 7)));
        assert_eq!(guards.take(0), None);
        assert_eq!(guards.take(2), None);
        guards.release(&"presenter", 9);
        assert_eq!(guards.take(1), Some(("presenter", 7)));
        assert_eq!(guards.take(5), None);
    }

    #[test]
    fn a_later_release_covers_pictures_handed_out_after_the_earlier_one() {
        let mut guards = Guards::new(2);
        guards.hand_out(0);
        guards.release(&1_u8, 3);
        guards.hand_out(1);
        guards.release(&1_u8, 4);
        assert_eq!(guards.take(0), Some((1, 3)));
        assert_eq!(guards.take(1), Some((1, 4)));
    }
}
