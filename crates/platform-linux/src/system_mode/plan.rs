use openremote_media::{DisplayInfo, Point, Size};

use crate::display_id::display_id;

const KHZ_TO_MILLIHZ: u64 = 1_000_000;
const SCALE_ONE_MILLI: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Framebuffer {
    pub(crate) id: u32,
    pub(crate) size: Size,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scanout {
    pub(crate) crtc: u32,
    pub(crate) mode: Size,
    pub(crate) refresh_millihz: u32,
    pub(crate) framebuffer: Option<Framebuffer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConnectorFacts {
    pub(crate) name: String,
    pub(crate) connected: bool,
    pub(crate) scanout: Option<Scanout>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DisplayFacts {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) size: Size,
    pub(crate) refresh_millihz: u32,
    pub(crate) origin: Point,
    pub(crate) is_primary: bool,
    pub(crate) is_virtual: bool,
    pub(crate) crtc: u32,
    pub(crate) capturable: bool,
}

pub(crate) fn displays(connectors: &[ConnectorFacts], virtual_names: &[String]) -> Vec<DisplayFacts> {
    let mut lit: Vec<(&ConnectorFacts, &Scanout)> = connectors
        .iter()
        .filter(|connector| connector.connected)
        .filter_map(|connector| connector.scanout.as_ref().map(|scanout| (connector, scanout)))
        .collect();
    lit.sort_by(|left, right| left.0.name.cmp(&right.0.name));
    let mut next_x = 0_i32;
    let mut result = Vec::with_capacity(lit.len());
    for (connector, scanout) in lit {
        result.push(DisplayFacts {
            id: display_id(&connector.name),
            name: connector.name.clone(),
            size: scanout.mode,
            refresh_millihz: scanout.refresh_millihz,
            origin: Point { x: next_x, y: 0 },
            is_primary: result.is_empty(),
            is_virtual: virtual_names.contains(&connector.name),
            crtc: scanout.crtc,
            capturable: scanout
                .framebuffer
                .is_some_and(|framebuffer| framebuffer.size == scanout.mode),
        });
        next_x = next_x.saturating_add(i32::try_from(scanout.mode.w).unwrap_or(i32::MAX));
    }
    result
}

impl DisplayFacts {
    pub(crate) fn info(&self) -> DisplayInfo {
        DisplayInfo {
            id: self.id,
            name: self.name.clone(),
            pixel_size: self.size,
            logical_size: self.size,
            scale_milli: SCALE_ONE_MILLI,
            refresh_millihz: self.refresh_millihz,
            origin: self.origin,
            is_primary: self.is_primary,
            is_virtual: self.is_virtual,
        }
    }
}

pub(crate) fn refresh_millihz(clock_khz: u32, horizontal_total: u16, vertical_total: u16) -> u32 {
    let pixels = u64::from(horizontal_total) * u64::from(vertical_total);
    if pixels == 0 {
        return 0;
    }
    let millihz = u64::from(clock_khz) * KHZ_TO_MILLIHZ / pixels;
    u32::try_from(millihz).unwrap_or(u32::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tracking {
    Lost,
    Waiting,
    Following(u32),
}

pub(crate) fn tracked_framebuffer(facts: &ConnectorFacts, crtc: u32, size: Size) -> Tracking {
    let Some(scanout) = facts
        .scanout
        .as_ref()
        .filter(|scanout| facts.connected && scanout.crtc == crtc && scanout.mode == size)
    else {
        return Tracking::Lost;
    };
    match scanout.framebuffer {
        None => Tracking::Waiting,
        Some(framebuffer) if framebuffer.size == size => Tracking::Following(framebuffer.id),
        Some(_) => Tracking::Lost,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlaneKind {
    Overlay,
    Primary,
    Cursor,
}

impl PlaneKind {
    pub(crate) fn from_raw(value: u64) -> Option<Self> {
        match value {
            0 => Some(Self::Overlay),
            1 => Some(Self::Primary),
            2 => Some(Self::Cursor),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaneFacts {
    pub(crate) id: u32,
    pub(crate) kind: PlaneKind,
    pub(crate) serves: Vec<u32>,
}

pub(crate) fn pick_plane(planes: &[PlaneFacts], crtc: u32, kind: PlaneKind) -> Option<u32> {
    planes
        .iter()
        .find(|plane| plane.kind == kind && plane.serves.contains(&crtc))
        .map(|plane| plane.id)
}

pub(crate) fn preferred_card(connected_counts: &[usize]) -> Option<usize> {
    connected_counts
        .iter()
        .position(|&count| count > 0)
        .or_else(|| (!connected_counts.is_empty()).then_some(0))
}

pub(crate) fn signed(raw: u64) -> i32 {
    i32::try_from(raw.cast_signed()).unwrap_or(0)
}

pub(crate) fn cursor_point(plane_x: u64, plane_y: u64, hotspot_x: u64, hotspot_y: u64) -> Point {
    Point {
        x: signed(plane_x).saturating_add(signed(hotspot_x)),
        y: signed(plane_y).saturating_add(signed(hotspot_y)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Size = Size { w: 1920, h: 1080 };

    fn scanout(crtc: u32, mode: Size, fb: Option<Framebuffer>) -> Scanout {
        Scanout {
            crtc,
            mode,
            refresh_millihz: 60_000,
            framebuffer: fb,
        }
    }

    fn lit(name: &str, crtc: u32, mode: Size) -> ConnectorFacts {
        ConnectorFacts {
            name: name.to_owned(),
            connected: true,
            scanout: Some(scanout(
                crtc,
                mode,
                Some(Framebuffer {
                    id: 70 + crtc,
                    size: mode,
                }),
            )),
        }
    }

    #[test]
    fn displays_are_laid_out_left_to_right_by_connector_name() {
        let connectors = [lit("HDMI-A-2", 2, Size::new(1280, 720)), lit("HDMI-A-1", 1, HD)];
        let result = displays(&connectors, &[]);
        let layout: Vec<_> = result
            .iter()
            .map(|d| (d.name.as_str(), d.origin.x, d.is_primary))
            .collect();
        assert_eq!(layout, vec![("HDMI-A-1", 0, true), ("HDMI-A-2", 1920, false)]);
        assert_eq!(result[0].id, display_id("HDMI-A-1"));
    }

    #[test]
    fn connectors_without_a_monitor_or_a_mode_are_not_displays() {
        let unplugged = ConnectorFacts {
            name: "DP-1".to_owned(),
            connected: false,
            scanout: None,
        };
        let dark = ConnectorFacts {
            name: "DP-2".to_owned(),
            connected: true,
            scanout: None,
        };
        assert_eq!(displays(&[unplugged, dark], &[]), Vec::new());
    }

    #[test]
    fn the_forced_connector_is_reported_as_virtual() {
        let connectors = [lit("HDMI-A-1", 1, HD), lit("DP-1", 2, HD)];
        let result = displays(&connectors, &["DP-1".to_owned()]);
        let flags: Vec<_> = result.iter().map(|d| (d.name.as_str(), d.is_virtual)).collect();
        assert_eq!(flags, vec![("DP-1", true), ("HDMI-A-1", false)]);
    }

    #[test]
    fn a_framebuffer_that_differs_from_the_mode_cannot_be_captured_whole() {
        let mut connector = lit("DP-1", 1, HD);
        connector.scanout = Some(scanout(
            1,
            HD,
            Some(Framebuffer {
                id: 9,
                size: Size::new(3840, 1080),
            }),
        ));
        let mut idle = lit("DP-2", 2, HD);
        idle.scanout = Some(scanout(2, HD, None));
        let result = displays(&[connector, idle, lit("DP-3", 3, HD)], &[]);
        let capturable: Vec<_> = result.iter().map(|d| d.capturable).collect();
        assert_eq!(capturable, vec![false, false, true]);
    }

    #[test]
    fn display_info_carries_the_connector_facts() {
        let result = displays(&[lit("HDMI-A-1", 1, HD)], &["HDMI-A-1".to_owned()]);
        let info = result[0].info();
        assert_eq!(info.name, "HDMI-A-1");
        assert_eq!(
            (info.pixel_size, info.logical_size, info.scale_milli),
            (HD, HD, 1000)
        );
        assert_eq!(info.refresh_millihz, 60_000);
        assert!(info.is_primary && info.is_virtual);
    }

    #[test]
    fn the_refresh_rate_comes_from_the_pixel_clock_and_the_totals() {
        assert_eq!(refresh_millihz(148_500, 2200, 1125), 60_000);
        assert_eq!(refresh_millihz(74_250, 2200, 1125), 30_000);
        assert_eq!(refresh_millihz(148_352, 2200, 1125), 59_940);
        assert_eq!(refresh_millihz(1, 0, 1125), 0);
    }

    #[test]
    fn a_capture_target_is_alive_while_its_crtc_and_mode_stay_the_same() {
        let connector = lit("HDMI-A-1", 1, HD);
        assert_eq!(tracked_framebuffer(&connector, 1, HD), Tracking::Following(71));
        assert_eq!(tracked_framebuffer(&connector, 2, HD), Tracking::Lost);
        assert_eq!(
            tracked_framebuffer(&connector, 1, Size::new(1280, 720)),
            Tracking::Lost
        );
    }

    #[test]
    fn a_target_that_is_unplugged_or_dark_is_gone() {
        let mut unplugged = lit("HDMI-A-1", 1, HD);
        unplugged.connected = false;
        assert_eq!(tracked_framebuffer(&unplugged, 1, HD), Tracking::Lost);
        let mut dark = lit("HDMI-A-1", 1, HD);
        dark.scanout = None;
        assert_eq!(tracked_framebuffer(&dark, 1, HD), Tracking::Lost);
    }

    #[test]
    fn a_target_that_has_nothing_scanned_out_yet_stays_alive_without_a_framebuffer() {
        let mut waiting = lit("HDMI-A-1", 1, HD);
        waiting.scanout = Some(scanout(1, HD, None));
        assert_eq!(tracked_framebuffer(&waiting, 1, HD), Tracking::Waiting);
    }

    #[test]
    fn a_target_whose_framebuffer_changes_size_is_gone() {
        let mut resized = lit("HDMI-A-1", 1, HD);
        resized.scanout = Some(scanout(
            1,
            HD,
            Some(Framebuffer {
                id: 5,
                size: Size::new(1280, 720),
            }),
        ));
        assert_eq!(tracked_framebuffer(&resized, 1, HD), Tracking::Lost);
    }

    fn planes() -> Vec<PlaneFacts> {
        vec![
            PlaneFacts {
                id: 30,
                kind: PlaneKind::Primary,
                serves: vec![1],
            },
            PlaneFacts {
                id: 31,
                kind: PlaneKind::Cursor,
                serves: vec![1],
            },
            PlaneFacts {
                id: 40,
                kind: PlaneKind::Primary,
                serves: vec![2],
            },
            PlaneFacts {
                id: 41,
                kind: PlaneKind::Overlay,
                serves: vec![1, 2],
            },
        ]
    }

    #[test]
    fn each_crtc_gets_its_own_primary_and_cursor_plane() {
        let planes = planes();
        assert_eq!(pick_plane(&planes, 1, PlaneKind::Primary), Some(30));
        assert_eq!(pick_plane(&planes, 2, PlaneKind::Primary), Some(40));
        assert_eq!(pick_plane(&planes, 1, PlaneKind::Cursor), Some(31));
        assert_eq!(pick_plane(&planes, 2, PlaneKind::Cursor), None);
        assert_eq!(pick_plane(&planes, 3, PlaneKind::Primary), None);
    }

    #[test]
    fn plane_types_follow_the_kernel_values() {
        assert_eq!(PlaneKind::from_raw(0), Some(PlaneKind::Overlay));
        assert_eq!(PlaneKind::from_raw(1), Some(PlaneKind::Primary));
        assert_eq!(PlaneKind::from_raw(2), Some(PlaneKind::Cursor));
        assert_eq!(PlaneKind::from_raw(3), None);
    }

    #[test]
    fn the_first_card_with_a_monitor_is_preferred_and_otherwise_the_first_card() {
        assert_eq!(preferred_card(&[0, 2, 1]), Some(1));
        assert_eq!(preferred_card(&[0, 0]), Some(0));
        assert_eq!(preferred_card(&[]), None);
    }

    #[test]
    fn the_cursor_plane_position_is_shifted_by_the_hotspot() {
        assert_eq!(cursor_point(100, 200, 4, 6), Point { x: 104, y: 206 });
        assert_eq!(
            cursor_point((-3_i64).cast_unsigned(), 10, 5, 0),
            Point { x: 2, y: 10 }
        );
    }

    #[test]
    fn signed_plane_properties_are_read_as_two_s_complement() {
        assert_eq!(signed((-1_i64).cast_unsigned()), -1);
        assert_eq!(signed(42), 42);
        assert_eq!(signed(u64::MAX / 2), 0);
    }
}
