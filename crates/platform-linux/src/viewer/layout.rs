use openremote_media::{Rect, Size};

pub(crate) fn fit(content: Size, surface: Size) -> Rect {
    if content.w == 0 || content.h == 0 || surface.w == 0 || surface.h == 0 {
        return Rect::new(0, 0, surface.w, surface.h);
    }
    let by_width = u64::from(surface.w) * u64::from(content.h);
    let by_height = u64::from(surface.h) * u64::from(content.w);
    let (w, h) = if by_width <= by_height {
        (surface.w, scaled(surface.w, content.h, content.w))
    } else {
        (scaled(surface.h, content.w, content.h), surface.h)
    };
    Rect::new((surface.w - w) / 2, (surface.h - h) / 2, w, h)
}

pub(crate) fn thumbnail(content: Size, max_edge: u32) -> Size {
    let long = content.w.max(content.h);
    if long <= max_edge || long == 0 {
        return content;
    }
    let short = scaled(max_edge, content.w.min(content.h), long).max(1);
    if content.w >= content.h {
        Size::new(max_edge, short)
    } else {
        Size::new(short, max_edge)
    }
}

pub(crate) fn drawable(logical: Size, scale_milli: u32) -> Size {
    Size::new(
        scaled(logical.w, scale_milli, 1000),
        scaled(logical.h, scale_milli, 1000),
    )
}

fn scaled(value: u32, numerator: u32, denominator: u32) -> u32 {
    let exact = u64::from(value) * u64::from(numerator);
    let rounded = (exact + u64::from(denominator) / 2) / u64::from(denominator);
    u32::try_from(rounded).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_is_centered_with_its_aspect_kept() {
        let cases = [
            (
                Size::new(3840, 2160),
                Size::new(3840, 2160),
                Rect::new(0, 0, 3840, 2160),
            ),
            (
                Size::new(3840, 2160),
                Size::new(1920, 1080),
                Rect::new(0, 0, 1920, 1080),
            ),
            (
                Size::new(1920, 1080),
                Size::new(1920, 1200),
                Rect::new(0, 60, 1920, 1080),
            ),
            (
                Size::new(1920, 1200),
                Size::new(1920, 1080),
                Rect::new(96, 0, 1728, 1080),
            ),
            (
                Size::new(1000, 1000),
                Size::new(500, 300),
                Rect::new(100, 0, 300, 300),
            ),
            (Size::new(0, 0), Size::new(500, 300), Rect::new(0, 0, 500, 300)),
        ];
        for (content, surface, expected) in cases {
            assert_eq!(fit(content, surface), expected, "{content:?} in {surface:?}");
        }
    }

    #[test]
    fn a_thumbnail_keeps_the_aspect_and_bounds_the_longest_edge() {
        let cases = [
            (Size::new(3840, 2160), 480, Size::new(480, 270)),
            (Size::new(2160, 3840), 480, Size::new(270, 480)),
            (Size::new(400, 300), 480, Size::new(400, 300)),
            (Size::new(5000, 10), 480, Size::new(480, 1)),
            (Size::new(0, 0), 480, Size::new(0, 0)),
        ];
        for (content, max_edge, expected) in cases {
            assert_eq!(
                thumbnail(content, max_edge),
                expected,
                "{content:?} at {max_edge}"
            );
        }
    }

    #[test]
    fn the_drawable_size_is_the_logical_size_times_the_scale() {
        assert_eq!(drawable(Size::new(1280, 800), 2000), Size::new(2560, 1600));
        assert_eq!(drawable(Size::new(1280, 800), 1000), Size::new(1280, 800));
        assert_eq!(drawable(Size::new(1001, 333), 1500), Size::new(1502, 500));
        assert_eq!(drawable(Size::new(0, 0), 2000), Size::new(0, 0));
    }
}
