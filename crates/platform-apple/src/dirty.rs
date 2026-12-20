use openremote_media::{Rect, Size};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PointRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

pub(crate) fn to_pixels(rects: &[PointRect], reported_in: Size, frame: Size) -> Vec<Rect> {
    let scale_x = f64::from(frame.w) / f64::from(reported_in.w.max(1));
    let scale_y = f64::from(frame.h) / f64::from(reported_in.h.max(1));
    rects
        .iter()
        .filter_map(|rect| {
            let left = clamp((rect.x * scale_x).floor(), frame.w);
            let top = clamp((rect.y * scale_y).floor(), frame.h);
            let right = clamp(((rect.x + rect.w) * scale_x).ceil(), frame.w);
            let bottom = clamp(((rect.y + rect.h) * scale_y).ceil(), frame.h);
            (right > left && bottom > top).then(|| Rect::new(left, top, right - left, bottom - top))
        })
        .collect()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn clamp(value: f64, limit: u32) -> u32 {
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= f64::from(limit) {
        limit
    } else {
        value as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> PointRect {
        PointRect { x, y, w, h }
    }

    #[test]
    fn rects_in_frame_pixels_pass_through() {
        let frame = Size::new(1920, 1080);
        assert_eq!(
            to_pixels(&[rect(10.0, 20.0, 30.0, 40.0)], frame, frame),
            vec![Rect::new(10, 20, 30, 40)]
        );
    }

    #[test]
    fn fractional_edges_grow_outward() {
        let frame = Size::new(100, 100);
        assert_eq!(
            to_pixels(&[rect(10.5, 20.2, 5.0, 5.0)], frame, frame),
            vec![Rect::new(10, 20, 6, 6)]
        );
    }

    #[test]
    fn rects_scale_from_the_reported_space_to_the_frame() {
        let reported = Size::new(4112, 2658);
        let frame = Size::new(2056, 1329);
        assert_eq!(
            to_pixels(&[rect(100.0, 51.0, 200.0, 99.0)], reported, frame),
            vec![Rect::new(50, 25, 100, 50)]
        );
    }

    #[test]
    fn rects_are_clipped_to_the_frame_and_empty_ones_dropped() {
        let frame = Size::new(100, 50);
        let rects = [
            rect(90.0, 40.0, 20.0, 20.0),
            rect(-10.0, -10.0, 15.0, 15.0),
            rect(200.0, 0.0, 5.0, 5.0),
        ];
        assert_eq!(
            to_pixels(&rects, frame, frame),
            vec![Rect::new(90, 40, 10, 10), Rect::new(0, 0, 5, 5)]
        );
        assert_eq!(to_pixels(&[rect(f64::NAN, 0.0, 1.0, 1.0)], frame, frame), []);
    }
}
