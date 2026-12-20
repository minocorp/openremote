#[derive(Debug)]
pub(crate) struct ChangeTracker {
    seen: isize,
}

impl ChangeTracker {
    pub(crate) const fn new(count: isize) -> Self {
        Self { seen: count }
    }

    pub(crate) const fn wrote(&mut self, count: isize) {
        self.seen = count;
    }

    pub(crate) fn changed_by_someone_else(&mut self, count: isize) -> bool {
        std::mem::replace(&mut self.seen, count) != count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_change_count_is_reported_once() {
        let mut tracker = ChangeTracker::new(4);
        assert!(!tracker.changed_by_someone_else(4));
        assert!(tracker.changed_by_someone_else(5));
        assert!(!tracker.changed_by_someone_else(5));
    }

    #[test]
    fn our_own_writes_are_not_reported_as_copies() {
        let mut tracker = ChangeTracker::new(4);
        tracker.wrote(6);
        assert!(!tracker.changed_by_someone_else(6));
        assert!(tracker.changed_by_someone_else(7));
    }
}
