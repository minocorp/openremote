use openremote_media::DisplayInfo;

#[derive(Debug)]
pub(crate) struct ChangeFilter {
    last: Vec<DisplayInfo>,
}

impl ChangeFilter {
    pub(crate) fn new(current: Vec<DisplayInfo>) -> Self {
        Self { last: current }
    }

    pub(crate) fn offer(&mut self, displays: Vec<DisplayInfo>) -> Option<Vec<DisplayInfo>> {
        if displays == self.last {
            return None;
        }
        self.last.clone_from(&displays);
        Some(displays)
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{Point, Size};

    use super::*;

    fn display(id: u32, width: u32) -> DisplayInfo {
        DisplayInfo {
            id,
            name: "Mac mini".to_owned(),
            pixel_size: Size::new(width, 1080),
            logical_size: Size::new(width, 1080),
            scale_milli: 1000,
            refresh_millihz: 60_000,
            origin: Point { x: 0, y: 0 },
            is_primary: id == 1,
            is_virtual: false,
        }
    }

    #[test]
    fn the_arrangement_seen_when_watching_starts_is_not_reported() {
        let mut filter = ChangeFilter::new(vec![display(1, 1920)]);

        assert_eq!(filter.offer(vec![display(1, 1920)]), None);
    }

    #[test]
    fn each_change_is_reported_once() {
        let mut filter = ChangeFilter::new(vec![display(1, 1920)]);
        let wider = vec![display(1, 2560)];
        let added = vec![display(1, 2560), display(2, 1920)];

        assert_eq!(filter.offer(wider.clone()), Some(wider.clone()));
        assert_eq!(filter.offer(wider), None);
        assert_eq!(filter.offer(added.clone()), Some(added.clone()));
        assert_eq!(filter.offer(added), None);
    }

    #[test]
    fn going_back_to_an_earlier_arrangement_is_a_change() {
        let mut filter = ChangeFilter::new(vec![display(1, 1920)]);

        filter.offer(vec![display(1, 2560)]);

        assert_eq!(filter.offer(vec![display(1, 1920)]), Some(vec![display(1, 1920)]));
    }
}
