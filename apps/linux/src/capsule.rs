use crate::generated::tokens::capsule::{REVEAL_DWELL_MS, REVEAL_EDGE};

#[derive(Debug, Default)]
pub(crate) struct Capsule {
    edge_since_ms: Option<u64>,
    shown: bool,
}

impl Capsule {
    pub(crate) fn pointer(&mut self, y: f64, bar_height: f64, now_ms: u64) -> bool {
        if y <= REVEAL_EDGE {
            let since = *self.edge_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(since) >= u64::from(REVEAL_DWELL_MS) {
                self.shown = true;
            }
        } else {
            self.edge_since_ms = None;
            if y > bar_height {
                self.shown = false;
            }
        }
        self.shown
    }

    pub(crate) fn tick(&mut self, now_ms: u64) -> bool {
        if self
            .edge_since_ms
            .is_some_and(|since| now_ms.saturating_sub(since) >= u64::from(REVEAL_DWELL_MS))
        {
            self.shown = true;
        }
        self.shown
    }

    pub(crate) fn hide(&mut self) {
        self.edge_since_ms = None;
        self.shown = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: f64 = 46.0;

    #[test]
    fn the_capsule_appears_after_the_pointer_rests_at_the_top_edge() {
        let mut capsule = Capsule::default();
        assert!(!capsule.pointer(4.0, BAR, 1_000));
        assert!(!capsule.pointer(2.0, BAR, 1_200));
        assert!(capsule.pointer(2.0, BAR, 1_300));
    }

    #[test]
    fn resting_without_moving_reveals_it_when_the_dwell_timer_fires() {
        let mut capsule = Capsule::default();
        capsule.pointer(0.0, BAR, 0);
        assert!(!capsule.tick(299));
        assert!(capsule.tick(300));
    }

    #[test]
    fn passing_through_the_edge_does_not_reveal_it() {
        let mut capsule = Capsule::default();
        capsule.pointer(1.0, BAR, 0);
        capsule.pointer(20.0, BAR, 100);
        assert!(!capsule.tick(1_000));
    }

    #[test]
    fn the_capsule_stays_while_the_pointer_is_on_it_and_goes_when_it_leaves() {
        let mut capsule = Capsule::default();
        capsule.pointer(0.0, BAR, 0);
        assert!(capsule.pointer(0.0, BAR, 300));
        assert!(capsule.pointer(30.0, BAR, 400));
        assert!(!capsule.pointer(200.0, BAR, 500));
    }

    #[test]
    fn hiding_forgets_the_dwell() {
        let mut capsule = Capsule::default();
        capsule.pointer(0.0, BAR, 0);
        capsule.hide();
        assert!(!capsule.tick(1_000));
    }
}
