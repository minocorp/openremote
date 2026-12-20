use openremote_media::{Rect, Size};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RefinedArea {
    frame: Size,
    rects: Vec<Rect>,
}

impl RefinedArea {
    pub(crate) fn new(frame: Size) -> Self {
        Self {
            frame,
            rects: Vec::new(),
        }
    }

    pub(crate) fn refine(&mut self, rect: Rect) -> bool {
        let inside = rect
            .x
            .checked_add(rect.w)
            .is_some_and(|right| right <= self.frame.w)
            && rect
                .y
                .checked_add(rect.h)
                .is_some_and(|bottom| bottom <= self.frame.h);
        if !inside || rect.is_empty() {
            return false;
        }
        self.remove(rect);
        self.rects.push(rect);
        true
    }

    pub(crate) fn invalidate(&mut self, rect: Rect) -> Vec<Rect> {
        let cleared = self
            .rects
            .iter()
            .filter_map(|refined| refined.intersect(rect))
            .collect();
        self.remove(rect);
        cleared
    }

    #[cfg(test)]
    pub(crate) fn contains(&self, x: u32, y: u32) -> bool {
        self.rects
            .iter()
            .any(|rect| rect.intersect(Rect::new(x, y, 1, 1)).is_some())
    }

    fn remove(&mut self, cut: Rect) {
        self.rects = self.rects.iter().flat_map(|&rect| subtract(rect, cut)).collect();
    }
}

fn subtract(rect: Rect, cut: Rect) -> Vec<Rect> {
    let Some(overlap) = rect.intersect(cut) else {
        return vec![rect];
    };
    [
        Rect::new(rect.x, rect.y, rect.w, overlap.y - rect.y),
        Rect::new(rect.x, overlap.bottom(), rect.w, rect.bottom() - overlap.bottom()),
        Rect::new(rect.x, overlap.y, overlap.x - rect.x, overlap.h),
        Rect::new(
            overlap.right(),
            overlap.y,
            rect.right() - overlap.right(),
            overlap.h,
        ),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> RefinedArea {
        RefinedArea::new(Size::new(600, 300))
    }

    fn covered(area: &RefinedArea) -> u64 {
        area.rects
            .iter()
            .map(|rect| u64::from(rect.w) * u64::from(rect.h))
            .sum()
    }

    #[test]
    fn a_refined_tile_is_marked() {
        let mut area = area();
        assert!(area.refine(Rect::new(0, 0, 256, 256)));
        assert!(area.contains(0, 0) && area.contains(255, 255));
        assert!(!area.contains(256, 0));
    }

    #[test]
    fn tiles_reaching_outside_the_frame_are_refused() {
        let mut area = area();
        assert!(!area.refine(Rect::new(512, 256, 256, 256)));
        assert!(!area.refine(Rect::new(700, 0, 10, 10)));
        assert!(!area.refine(Rect::new(u32::MAX, 0, 10, 10)));
        assert!(!area.refine(Rect::new(0, 0, 0, 10)));
        assert!(area.refine(Rect::new(512, 256, 88, 44)));
        assert!(area.contains(599, 299));
    }

    #[test]
    fn invalidating_unmarks_only_the_dirty_part() {
        let mut area = area();
        area.refine(Rect::new(0, 0, 256, 256));
        assert_eq!(
            area.invalidate(Rect::new(100, 100, 10, 20)),
            vec![Rect::new(100, 100, 10, 20)]
        );
        assert!(!area.contains(105, 110));
        assert!(
            area.contains(99, 100)
                && area.contains(110, 100)
                && area.contains(105, 99)
                && area.contains(105, 120)
        );
        assert_eq!(covered(&area), 256 * 256 - 10 * 20);
    }

    #[test]
    fn invalidating_twice_clears_nothing_the_second_time() {
        let mut area = area();
        area.refine(Rect::new(0, 0, 256, 256));
        area.invalidate(Rect::new(10, 10, 5, 5));
        assert_eq!(area.invalidate(Rect::new(10, 10, 5, 5)), []);
    }

    #[test]
    fn invalidating_an_unrefined_region_clears_nothing() {
        let mut area = area();
        area.refine(Rect::new(0, 0, 256, 256));
        assert_eq!(area.invalidate(Rect::new(300, 0, 50, 50)), []);
        assert_eq!(covered(&area), 256 * 256);
    }

    #[test]
    fn a_dirty_rect_spanning_tiles_clears_each_overlap() {
        let mut area = area();
        area.refine(Rect::new(0, 0, 256, 256));
        area.refine(Rect::new(256, 0, 256, 256));
        let mut cleared = area.invalidate(Rect::new(250, 0, 12, 4));
        cleared.sort_by_key(|rect| rect.x);
        assert_eq!(cleared, vec![Rect::new(250, 0, 6, 4), Rect::new(256, 0, 6, 4)]);
    }

    #[test]
    fn refining_the_same_tile_again_does_not_double_count() {
        let mut area = area();
        area.refine(Rect::new(0, 0, 256, 256));
        area.refine(Rect::new(0, 0, 256, 256));
        assert_eq!(covered(&area), 256 * 256);
        assert_eq!(
            area.invalidate(Rect::new(0, 0, 1, 1)),
            vec![Rect::new(0, 0, 1, 1)]
        );
    }

    #[test]
    fn a_tile_refined_after_invalidation_is_marked_again() {
        let mut area = area();
        area.refine(Rect::new(0, 0, 256, 256));
        area.invalidate(Rect::new(0, 0, 600, 300));
        assert!(!area.contains(0, 0));
        area.refine(Rect::new(0, 0, 256, 256));
        assert!(area.contains(0, 0));
    }
}
