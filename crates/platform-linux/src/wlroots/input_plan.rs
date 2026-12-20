use openremote_media::{DisplayInfo, PointerAt, ScrollPhase, ScrollUnit};

use crate::pointer::Region;
use crate::scroll::smooth_pixels;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Absolute {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) x_extent: u32,
    pub(crate) y_extent: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Wheel,
    Finger,
    Continuous,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ScrollStep {
    Source(Source),
    Clicks { axis: Axis, value: f64, clicks: i32 },
    Smooth { axis: Axis, value: f64 },
    Stop(Axis),
}

pub(crate) fn absolute(displays: &[DisplayInfo], at: PointerAt) -> Option<Absolute> {
    let target = displays.iter().find(|display| display.id == at.display)?;
    let layout = layout_of(displays)?;
    let region = Region {
        x: target.origin.x,
        y: target.origin.y,
        w: target.logical_size.w,
        h: target.logical_size.h,
    };
    let (x, y) = region.point(at.x, at.y);
    Some(Absolute {
        x: within(x - f64::from(layout.x), layout.w),
        y: within(y - f64::from(layout.y), layout.h),
        x_extent: layout.w,
        y_extent: layout.h,
    })
}

fn layout_of(displays: &[DisplayInfo]) -> Option<Region> {
    let left = displays.iter().map(|display| display.origin.x).min()?;
    let top = displays.iter().map(|display| display.origin.y).min()?;
    let right = displays
        .iter()
        .map(|display| i64::from(display.origin.x) + i64::from(display.logical_size.w))
        .max()?;
    let bottom = displays
        .iter()
        .map(|display| i64::from(display.origin.y) + i64::from(display.logical_size.h))
        .max()?;
    let w = u32::try_from(right - i64::from(left)).ok().filter(|&w| w > 0)?;
    let h = u32::try_from(bottom - i64::from(top)).ok().filter(|&h| h > 0)?;
    Some(Region {
        x: left,
        y: top,
        w,
        h,
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn within(offset: f64, extent: u32) -> u32 {
    offset.round().clamp(0.0, f64::from(extent)) as u32
}

pub(crate) fn scroll_steps(dx: i32, dy: i32, unit: ScrollUnit, phase: ScrollPhase) -> Vec<ScrollStep> {
    let ends_momentum = phase == ScrollPhase::MomentumEnded;
    let axes = [(Axis::Vertical, dy), (Axis::Horizontal, dx)];
    let moving: Vec<(Axis, i32)> = axes.into_iter().filter(|&(_, delta)| delta != 0).collect();
    if moving.is_empty() && !ends_momentum {
        return Vec::new();
    }
    let mut steps = vec![ScrollStep::Source(source_of(unit, phase))];
    for (axis, delta) in moving {
        steps.push(match unit {
            ScrollUnit::Line => ScrollStep::Clicks {
                axis,
                value: -smooth_pixels(delta, unit),
                clicks: delta.saturating_neg(),
            },
            ScrollUnit::Pixel => ScrollStep::Smooth {
                axis,
                value: -smooth_pixels(delta, unit),
            },
        });
    }
    if ends_momentum {
        steps.push(ScrollStep::Stop(Axis::Vertical));
        steps.push(ScrollStep::Stop(Axis::Horizontal));
    }
    steps
}

fn source_of(unit: ScrollUnit, phase: ScrollPhase) -> Source {
    match (unit, phase) {
        (ScrollUnit::Line, _) => Source::Wheel,
        (ScrollUnit::Pixel, ScrollPhase::Began | ScrollPhase::Changed | ScrollPhase::Ended) => Source::Finger,
        (ScrollUnit::Pixel, _) => Source::Continuous,
    }
}

pub(crate) fn wayland_millis(now_us: u64) -> u32 {
    u32::try_from((now_us / 1000) & u64::from(u32::MAX)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use openremote_media::{Point, Size};

    use super::*;
    use crate::display_id::display_id;

    fn display(name: &str, x: i32, y: i32, w: u32, h: u32) -> DisplayInfo {
        DisplayInfo {
            id: display_id(name),
            name: name.to_owned(),
            pixel_size: Size::new(w * 2, h * 2),
            logical_size: Size::new(w, h),
            scale_milli: 2000,
            refresh_millihz: 60_000,
            origin: Point { x, y },
            is_primary: false,
            is_virtual: false,
        }
    }

    fn at(name: &str, x: u16, y: u16) -> PointerAt {
        PointerAt {
            display: display_id(name),
            x,
            y,
        }
    }

    #[test]
    fn a_single_display_maps_its_corners_onto_the_layout_extents() {
        let displays = [display("HDMI-A-1", 0, 0, 1920, 1080)];
        assert_eq!(
            absolute(&displays, at("HDMI-A-1", 0, 0)),
            Some(Absolute {
                x: 0,
                y: 0,
                x_extent: 1920,
                y_extent: 1080
            })
        );
        let far = absolute(&displays, at("HDMI-A-1", 65535, 65535));
        assert_eq!(far.map(|point| (point.x, point.y)), Some((1919, 1079)));
    }

    #[test]
    fn the_layout_extents_cover_all_displays_including_negative_origins() {
        let displays = [
            display("DP-1", -1920, 100, 1920, 1080),
            display("HDMI-A-1", 0, 0, 2560, 1440),
        ];
        let left_corner = absolute(&displays, at("DP-1", 0, 0));
        assert_eq!(
            left_corner,
            Some(Absolute {
                x: 0,
                y: 100,
                x_extent: 4480,
                y_extent: 1440
            })
        );
        let right_corner = absolute(&displays, at("HDMI-A-1", 65535, 65535));
        assert_eq!(right_corner.map(|point| (point.x, point.y)), Some((4479, 1439)));
    }

    #[test]
    fn a_pointer_on_an_unknown_display_has_no_position() {
        let displays = [display("HDMI-A-1", 0, 0, 1920, 1080)];
        assert_eq!(absolute(&displays, at("DP-9", 0, 0)), None);
        assert_eq!(absolute(&[], at("HDMI-A-1", 0, 0)), None);
    }

    #[test]
    fn a_display_without_area_has_no_position() {
        let displays = [display("HDMI-A-1", 0, 0, 0, 0)];
        assert_eq!(absolute(&displays, at("HDMI-A-1", 0, 0)), None);
    }

    #[test]
    fn wheel_clicks_scroll_content_the_way_the_viewer_asked() {
        assert_eq!(
            scroll_steps(0, 2, ScrollUnit::Line, ScrollPhase::None),
            vec![
                ScrollStep::Source(Source::Wheel),
                ScrollStep::Clicks {
                    axis: Axis::Vertical,
                    value: -30.0,
                    clicks: -2
                },
            ]
        );
        assert_eq!(
            scroll_steps(-1, 0, ScrollUnit::Line, ScrollPhase::None),
            vec![
                ScrollStep::Source(Source::Wheel),
                ScrollStep::Clicks {
                    axis: Axis::Horizontal,
                    value: 15.0,
                    clicks: 1
                },
            ]
        );
    }

    #[test]
    fn trackpad_pixels_keep_their_phase_as_the_scroll_source() {
        let sources: Vec<Source> = [
            ScrollPhase::None,
            ScrollPhase::Began,
            ScrollPhase::Changed,
            ScrollPhase::Ended,
            ScrollPhase::MomentumBegan,
            ScrollPhase::MomentumChanged,
        ]
        .into_iter()
        .map(|phase| match scroll_steps(3, 0, ScrollUnit::Pixel, phase)[0] {
            ScrollStep::Source(source) => source,
            other => panic!("the first step must name the source, not {other:?}"),
        })
        .collect();
        assert_eq!(
            sources,
            vec![
                Source::Continuous,
                Source::Finger,
                Source::Finger,
                Source::Finger,
                Source::Continuous,
                Source::Continuous
            ]
        );
    }

    #[test]
    fn pixel_deltas_are_sent_as_smooth_values_with_the_axis_sign_flipped() {
        assert_eq!(
            scroll_steps(4, -7, ScrollUnit::Pixel, ScrollPhase::Changed),
            vec![
                ScrollStep::Source(Source::Finger),
                ScrollStep::Smooth {
                    axis: Axis::Vertical,
                    value: 7.0
                },
                ScrollStep::Smooth {
                    axis: Axis::Horizontal,
                    value: -4.0
                },
            ]
        );
    }

    #[test]
    fn only_the_end_of_momentum_stops_the_axes() {
        let stops = scroll_steps(0, 0, ScrollUnit::Pixel, ScrollPhase::MomentumEnded);
        assert_eq!(
            stops,
            vec![
                ScrollStep::Source(Source::Continuous),
                ScrollStep::Stop(Axis::Vertical),
                ScrollStep::Stop(Axis::Horizontal),
            ]
        );
        assert_eq!(
            scroll_steps(0, 0, ScrollUnit::Pixel, ScrollPhase::Ended),
            Vec::new()
        );
    }

    #[test]
    fn a_scroll_without_movement_sends_nothing() {
        assert_eq!(
            scroll_steps(0, 0, ScrollUnit::Line, ScrollPhase::None),
            Vec::new()
        );
    }

    #[test]
    fn protocol_timestamps_wrap_around_every_49_days() {
        assert_eq!(wayland_millis(1_500_000), 1500);
        assert_eq!(wayland_millis((u64::from(u32::MAX) + 3) * 1000), 2);
    }
}
