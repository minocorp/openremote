use openremote_media::{Rect, Size};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    pub(crate) viewport: [f32; 4],
    pub(crate) scissor: Rect,
    pub(crate) footprint: [f32; 2],
}

pub(crate) fn place(video: Size, extent: Size, target: Size) -> Placement {
    let shown = fit(video, target);
    let width = float(shown.w) * float(extent.w.max(video.w)) / float(video.w.max(1));
    let height = float(shown.h) * float(extent.h.max(video.h)) / float(video.h.max(1));
    let one_to_one = shown.w == video.w && shown.h == video.h;
    Placement {
        viewport: [float(shown.x), float(shown.y), width, height],
        scissor: shown,
        footprint: if one_to_one {
            [0.0; 2]
        } else {
            [1.0 / width.max(1.0), 1.0 / height.max(1.0)]
        },
    }
}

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

pub(crate) fn panel_scale(scale_milli: u32) -> f32 {
    if scale_milli == 0 {
        return 1.0;
    }
    1000.0 / float(scale_milli)
}

fn float(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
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
    fn video_is_letterboxed_in_the_middle_of_the_surface() {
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
    fn thumbnails_keep_the_aspect_within_the_longest_edge() {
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
    fn placement_stretches_padded_textures_past_the_scissor_and_samples_a_footprint_only_when_scaling() {
        let cases = [
            (
                (
                    Size::new(1920, 1080),
                    Size::new(1920, 1080),
                    Size::new(1920, 1080),
                ),
                (
                    [0.0, 0.0, 1920.0, 1080.0],
                    Rect::new(0, 0, 1920, 1080),
                    [0.0, 0.0],
                ),
            ),
            (
                (
                    Size::new(1920, 1080),
                    Size::new(1920, 1088),
                    Size::new(1920, 1080),
                ),
                (
                    [0.0, 0.0, 1920.0, 1088.0],
                    Rect::new(0, 0, 1920, 1080),
                    [0.0, 0.0],
                ),
            ),
            (
                (
                    Size::new(3840, 2160),
                    Size::new(3840, 2160),
                    Size::new(1920, 1200),
                ),
                (
                    [0.0, 60.0, 1920.0, 1080.0],
                    Rect::new(0, 60, 1920, 1080),
                    [1.0 / 1920.0, 1.0 / 1080.0],
                ),
            ),
            (
                (Size::new(1920, 1080), Size::new(1920, 1088), Size::new(960, 540)),
                (
                    [0.0, 0.0, 960.0, 544.0],
                    Rect::new(0, 0, 960, 540),
                    [1.0 / 960.0, 1.0 / 544.0],
                ),
            ),
        ];
        for ((video, extent, target), (viewport, scissor, footprint)) in cases {
            assert_eq!(
                place(video, extent, target),
                Placement {
                    viewport,
                    scissor,
                    footprint
                },
                "{video:?} padded to {extent:?} on {target:?}"
            );
        }
    }

    #[test]
    fn the_panel_shrinks_the_swap_chain_by_the_display_scale_so_pixels_stay_one_to_one() {
        let cases = [(1000, 1.0), (2000, 0.5), (1250, 0.8), (0, 1.0)];
        for (scale_milli, expected) in cases {
            assert!(
                (panel_scale(scale_milli) - expected).abs() < 1e-6,
                "{scale_milli}"
            );
        }
    }
}
