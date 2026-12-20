use openremote_media::refine::TILE;
use openremote_media::{Rect, Size};

#[derive(Debug, Default)]
pub(crate) struct RefineFilter {
    epoch: Option<u32>,
    size: Size,
    columns: u32,
    dirtied: Vec<Option<u32>>,
}

impl RefineFilter {
    pub(crate) fn reset(&mut self, epoch: u32, size: Size) {
        let columns = size.w.div_ceil(TILE);
        let rows = size.h.div_ceil(TILE);
        *self = Self {
            epoch: Some(epoch),
            size,
            columns,
            dirtied: vec![None; index(columns * rows)],
        };
    }

    pub(crate) fn dirty(&mut self, epoch: u32, frame: u32, rects: &[Rect]) -> bool {
        if self.epoch != Some(epoch) {
            return false;
        }
        for &rect in rects {
            for cell in self.cells(rect) {
                self.dirtied[cell] = Some(frame);
            }
        }
        true
    }

    pub(crate) fn accepts(&self, epoch: u32, frame: u32, rect: Rect) -> bool {
        self.epoch == Some(epoch)
            && !rect.is_empty()
            && self
                .cells(rect)
                .all(|cell| self.dirtied[cell].is_none_or(|dirtied| dirtied <= frame))
    }

    fn cells(&self, rect: Rect) -> impl Iterator<Item = usize> + use<> {
        let columns = self.columns;
        let clipped = rect.intersect(Rect::new(0, 0, self.size.w, self.size.h));
        clipped.into_iter().flat_map(move |rect| {
            (rect.y / TILE..rect.bottom().div_ceil(TILE)).flat_map(move |row| {
                (rect.x / TILE..rect.right().div_ceil(TILE)).map(move |column| index(row * columns + column))
            })
        })
    }
}

fn index(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter() -> RefineFilter {
        let mut filter = RefineFilter::default();
        filter.reset(3, Size::new(1000, 600));
        filter
    }

    #[test]
    fn tiles_of_a_still_screen_are_shown() {
        let filter = filter();
        assert!(filter.accepts(3, 10, Rect::new(0, 0, 256, 256)));
    }

    #[test]
    fn a_tile_older_than_a_later_change_in_its_region_is_dropped() {
        let mut filter = filter();
        assert!(filter.dirty(3, 12, &[Rect::new(300, 300, 10, 10)]));
        assert!(!filter.accepts(3, 11, Rect::new(256, 256, 256, 256)));
        assert!(filter.accepts(3, 12, Rect::new(256, 256, 256, 256)));
        assert!(filter.accepts(3, 11, Rect::new(0, 0, 256, 256)));
    }

    #[test]
    fn a_tile_spanning_several_cells_needs_all_of_them_clean() {
        let mut filter = filter();
        filter.dirty(3, 20, &[Rect::new(600, 0, 1, 1)]);
        assert!(!filter.accepts(3, 19, Rect::new(400, 0, 300, 100)));
    }

    #[test]
    fn tiles_and_changes_from_another_epoch_are_ignored() {
        let mut filter = filter();
        assert!(!filter.dirty(2, 50, &[Rect::new(0, 0, 1000, 600)]));
        assert!(filter.accepts(3, 1, Rect::new(0, 0, 10, 10)));
        assert!(!filter.accepts(4, 1, Rect::new(0, 0, 10, 10)));
        assert!(!RefineFilter::default().accepts(0, 0, Rect::new(0, 0, 1, 1)));
    }

    #[test]
    fn empty_tiles_are_dropped() {
        assert!(!filter().accepts(3, 1, Rect::new(0, 0, 0, 10)));
    }
}
