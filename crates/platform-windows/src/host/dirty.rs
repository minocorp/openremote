use openremote_media::{Rect, Size};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DesktopRect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

pub(crate) fn stream_rects(desktop: Size, stream: Size, rects: &[DesktopRect]) -> Vec<Rect> {
    rects
        .iter()
        .filter_map(|rect| scaled(clamped(*rect, desktop)?, desktop, stream))
        .collect()
}

pub(crate) const fn whole(stream: Size) -> Rect {
    Rect::new(0, 0, stream.w, stream.h)
}

fn clamped(rect: DesktopRect, desktop: Size) -> Option<(u32, u32, u32, u32)> {
    let clamp = |value: i32, limit: u32| u32::try_from(value.max(0)).unwrap_or(0).min(limit);
    let left = clamp(rect.left, desktop.w);
    let top = clamp(rect.top, desktop.h);
    let right = clamp(rect.right, desktop.w);
    let bottom = clamp(rect.bottom, desktop.h);
    (right > left && bottom > top).then_some((left, top, right, bottom))
}

fn scaled((left, top, right, bottom): (u32, u32, u32, u32), desktop: Size, stream: Size) -> Option<Rect> {
    let down = |value: u32, from: u32, to: u32| {
        u32::try_from(u64::from(value) * u64::from(to) / u64::from(from)).ok()
    };
    let up = |value: u32, from: u32, to: u32| {
        u32::try_from((u64::from(value) * u64::from(to)).div_ceil(u64::from(from))).ok()
    };
    let x = down(left, desktop.w, stream.w)?;
    let y = down(top, desktop.h, stream.h)?;
    let right = up(right, desktop.w, stream.w)?.min(stream.w);
    let bottom = up(bottom, desktop.h, stream.h)?.min(stream.h);
    (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOUR_K: Size = Size::new(3840, 2160);

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> DesktopRect {
        DesktopRect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn rects_at_native_size_pass_through_unchanged() {
        assert_eq!(
            stream_rects(FOUR_K, FOUR_K, &[rect(10, 20, 110, 70)]),
            [Rect::new(10, 20, 100, 50)]
        );
    }

    #[test]
    fn rects_are_clamped_to_the_desktop_and_empty_ones_dropped() {
        assert_eq!(
            stream_rects(
                FOUR_K,
                FOUR_K,
                &[
                    rect(-5, -5, 10, 10),
                    rect(3800, 2100, 4000, 2300),
                    rect(50, 50, 50, 80),
                    rect(5000, 0, 5100, 10)
                ]
            ),
            [Rect::new(0, 0, 10, 10), Rect::new(3800, 2100, 40, 60)]
        );
    }

    #[test]
    fn rects_scale_outward_when_the_stream_is_smaller_than_the_desktop() {
        let stream = Size::new(2560, 1440);
        assert_eq!(
            stream_rects(FOUR_K, stream, &[rect(1, 1, 4, 4)]),
            [Rect::new(0, 0, 3, 3)]
        );
        assert_eq!(
            stream_rects(FOUR_K, stream, &[rect(0, 0, 3840, 2160)]),
            [whole(stream)]
        );
    }
}
