use ::pipewire as pw;
use openremote_media::CursorShape;
use pw::spa::param::video::VideoFormat;

use crate::cursor::ByteOrder;

#[derive(Debug)]
pub(super) struct CursorSample {
    pub(super) visible: bool,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) shape: Option<CursorShape>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Placement {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) visible: bool,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct CursorChange {
    pub(super) shape: Option<CursorShape>,
    pub(super) placement: Option<Placement>,
}

#[derive(Debug, Default)]
pub(super) struct CursorTracker {
    announced: Option<(u64, openremote_media::Point)>,
    placement: Option<Placement>,
}

impl CursorTracker {
    pub(super) fn observe(&mut self, sample: CursorSample) -> CursorChange {
        let shape = sample.shape.filter(|shape| {
            let key = (shape.id, shape.hotspot);
            let changed = self.announced != Some(key);
            self.announced = Some(key);
            changed
        });
        let (x, y) = match (self.placement, sample.visible) {
            (Some(last), false) => (last.x, last.y),
            _ => (sample.x, sample.y),
        };
        let placement = Placement {
            x,
            y,
            visible: sample.visible,
        };
        let placement = (self.placement != Some(placement)).then(|| {
            self.placement = Some(placement);
            placement
        });
        CursorChange { shape, placement }
    }
}

pub(super) fn byte_order(format: VideoFormat) -> Option<ByteOrder> {
    [
        (VideoFormat::RGBA, ByteOrder::Rgba),
        (VideoFormat::BGRA, ByteOrder::Bgra),
        (VideoFormat::ARGB, ByteOrder::Argb),
        (VideoFormat::ABGR, ByteOrder::Abgr),
    ]
    .into_iter()
    .find_map(|(known, order)| (known == format).then_some(order))
}

#[cfg(test)]
mod tests {
    use openremote_media::{Bytes, Point};

    use super::*;

    fn shape(id: u64, hotspot: Point) -> CursorShape {
        CursorShape {
            id,
            png: Bytes::new(),
            hotspot,
            scale_milli: 1000,
        }
    }

    fn sample(visible: bool, x: i32, y: i32, shape: Option<CursorShape>) -> CursorSample {
        CursorSample { visible, x, y, shape }
    }

    #[test]
    fn the_first_sample_announces_the_shape_and_the_place() {
        let mut tracker = CursorTracker::default();
        let arrow = shape(7, Point { x: 1, y: 2 });
        let change = tracker.observe(sample(true, 10, 20, Some(arrow.clone())));
        assert_eq!(change.shape, Some(arrow));
        assert_eq!(
            change.placement,
            Some(Placement {
                x: 10,
                y: 20,
                visible: true
            })
        );
    }

    #[test]
    fn an_unchanged_cursor_announces_nothing() {
        let mut tracker = CursorTracker::default();
        let arrow = shape(7, Point::default());
        tracker.observe(sample(true, 10, 20, Some(arrow.clone())));
        assert_eq!(
            tracker.observe(sample(true, 10, 20, Some(arrow))),
            CursorChange::default()
        );
        assert_eq!(
            tracker.observe(sample(true, 10, 20, None)),
            CursorChange::default()
        );
    }

    #[test]
    fn moving_announces_only_the_new_place() {
        let mut tracker = CursorTracker::default();
        tracker.observe(sample(true, 10, 20, None));
        let change = tracker.observe(sample(true, 11, 20, None));
        assert_eq!(change.shape, None);
        assert_eq!(
            change.placement,
            Some(Placement {
                x: 11,
                y: 20,
                visible: true
            })
        );
    }

    #[test]
    fn a_new_shape_or_a_new_hotspot_is_announced_again() {
        let mut tracker = CursorTracker::default();
        tracker.observe(sample(true, 0, 0, Some(shape(7, Point::default()))));
        let other = shape(8, Point::default());
        assert_eq!(
            tracker.observe(sample(true, 0, 0, Some(other.clone()))).shape,
            Some(other)
        );
        let shifted = shape(8, Point { x: 3, y: 3 });
        assert_eq!(
            tracker.observe(sample(true, 0, 0, Some(shifted.clone()))).shape,
            Some(shifted)
        );
    }

    #[test]
    fn a_hidden_cursor_keeps_its_last_place() {
        let mut tracker = CursorTracker::default();
        tracker.observe(sample(true, 10, 20, None));
        let change = tracker.observe(sample(false, -1, -1, None));
        assert_eq!(
            change.placement,
            Some(Placement {
                x: 10,
                y: 20,
                visible: false
            })
        );
        assert_eq!(
            tracker.observe(sample(false, 99, 99, None)),
            CursorChange::default()
        );
    }

    #[test]
    fn showing_the_cursor_again_is_announced() {
        let mut tracker = CursorTracker::default();
        tracker.observe(sample(true, 10, 20, None));
        tracker.observe(sample(false, 0, 0, None));
        let change = tracker.observe(sample(true, 10, 20, None));
        assert_eq!(
            change.placement,
            Some(Placement {
                x: 10,
                y: 20,
                visible: true
            })
        );
    }

    #[test]
    fn bitmap_formats_map_to_the_byte_order_in_memory() {
        assert_eq!(byte_order(VideoFormat::BGRA), Some(ByteOrder::Bgra));
        assert_eq!(byte_order(VideoFormat::RGBA), Some(ByteOrder::Rgba));
        assert_eq!(byte_order(VideoFormat::ARGB), Some(ByteOrder::Argb));
        assert_eq!(byte_order(VideoFormat::ABGR), Some(ByteOrder::Abgr));
        assert_eq!(byte_order(VideoFormat::BGRx), None);
        assert_eq!(byte_order(VideoFormat::Unknown), None);
    }
}
