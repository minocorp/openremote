use openremote_media::{Rect, Size};

const SPAN: f64 = 65_535.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SurfacePoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Viewport {
    content: Rect,
}

impl Viewport {
    pub(crate) fn new(stream: Size, surface: Size) -> Self {
        Self {
            content: fit(stream, surface),
        }
    }

    pub(crate) fn to_display(self, point: SurfacePoint) -> (u16, u16) {
        (
            onto_display(point.x, self.content.x, self.content.w),
            onto_display(point.y, self.content.y, self.content.h),
        )
    }

    pub(crate) fn to_surface(self, x: u16, y: u16) -> SurfacePoint {
        SurfacePoint {
            x: onto_surface(x, self.content.x, self.content.w),
            y: onto_surface(y, self.content.y, self.content.h),
        }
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

fn scaled(value: u32, numerator: u32, denominator: u32) -> u32 {
    let exact = u64::from(value) * u64::from(numerator);
    let rounded = (exact + u64::from(denominator) / 2) / u64::from(denominator);
    u32::try_from(rounded).unwrap_or(u32::MAX)
}

fn onto_display(value: f32, origin: u32, length: u32) -> u16 {
    if length == 0 {
        return 0;
    }
    let unit = ((f64::from(value) - f64::from(origin)) / f64::from(length)).clamp(0.0, 1.0);
    whole(unit * SPAN)
}

fn onto_surface(value: u16, origin: u32, length: u32) -> f32 {
    narrow(f64::from(origin) + f64::from(value) / SPAN * f64::from(length))
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(value: f64) -> u16 {
    value.round() as u16
}

#[expect(clippy::cast_possible_truncation)]
fn narrow(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> SurfacePoint {
        SurfacePoint { x, y }
    }

    #[test]
    fn a_wider_surface_letterboxes_left_and_right() {
        let view = Viewport::new(Size::new(1920, 1080), Size::new(2000, 1080));
        assert_eq!(view.content, Rect::new(40, 0, 1920, 1080));
        assert_eq!(view.to_display(point(40.0, 0.0)), (0, 0));
        assert_eq!(view.to_display(point(1960.0, 1080.0)), (65_535, 65_535));
        assert_eq!(view.to_display(point(1000.0, 540.0)), (32_768, 32_768));
    }

    #[test]
    fn points_in_the_bars_clamp_to_the_display_edge() {
        let view = Viewport::new(Size::new(1920, 1080), Size::new(1920, 1200));
        assert_eq!(view.content, Rect::new(0, 60, 1920, 1080));
        assert_eq!(view.to_display(point(-5.0, 10.0)), (0, 0));
        assert_eq!(view.to_display(point(5000.0, 1199.0)), (65_535, 65_535));
    }

    #[test]
    fn a_scaled_down_stream_still_spans_the_whole_display_range() {
        let view = Viewport::new(Size::new(5120, 2880), Size::new(1280, 720));
        assert_eq!(view.to_display(point(640.0, 360.0)), (32_768, 32_768));
        assert_eq!(view.to_display(point(1280.0, 720.0)), (65_535, 65_535));
    }

    #[test]
    fn display_positions_come_back_to_the_same_surface_pixel() {
        let view = Viewport::new(Size::new(2560, 1600), Size::new(1200, 900));
        for (x, y) in [(0.0, 112.0), (600.0, 450.0), (1199.0, 787.0)] {
            let (dx, dy) = view.to_display(point(x, y));
            let back = view.to_surface(dx, dy);
            assert!(
                (back.x - x).abs() < 0.05 && (back.y - y).abs() < 0.05,
                "{x},{y} -> {back:?}"
            );
        }
    }

    #[test]
    fn an_empty_surface_maps_everything_to_the_origin() {
        let view = Viewport::new(Size::new(1920, 1080), Size::new(0, 0));
        assert_eq!(view.to_display(point(10.0, 10.0)), (0, 0));
    }
}
