use std::hash::{DefaultHasher, Hash, Hasher};

use openremote_media::CursorPosition;
use sha2::{Digest, Sha256};

const NORMALIZED_MAX: f64 = 65535.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bounds {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

#[derive(Debug, Default)]
pub(crate) struct CursorTracker {
    shape: Option<u64>,
    position: Option<CursorPosition>,
}

impl CursorTracker {
    pub(crate) fn shape_changed(&mut self, fingerprint: u64) -> bool {
        self.shape.replace(fingerprint) != Some(fingerprint)
    }

    pub(crate) fn moved(&mut self, position: CursorPosition) -> bool {
        self.position.replace(position) != Some(position)
    }
}

pub(crate) fn position(display: u32, x: f64, y: f64, bounds: Bounds) -> CursorPosition {
    let inside = x >= bounds.x && y >= bounds.y && x < bounds.x + bounds.w && y < bounds.y + bounds.h;
    CursorPosition {
        display,
        x: normalized(x - bounds.x, bounds.w),
        y: normalized(y - bounds.y, bounds.h),
        visible: inside,
    }
}

pub(crate) fn pick_representation(pixel_widths: &[usize], wanted: f64) -> Option<usize> {
    let fitting = pixel_widths
        .iter()
        .enumerate()
        .filter(|(_, width)| width_as_f64(**width) >= wanted)
        .min_by_key(|(_, width)| **width);
    let largest = pixel_widths.iter().enumerate().max_by_key(|(_, width)| **width);
    fitting.or(largest).map(|(index, _)| index)
}

pub(crate) fn fingerprint(hotspot: (i32, i32), width: usize, pixels: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    (hotspot, width, pixels).hash(&mut hasher);
    hasher.finish()
}

pub(crate) fn shape_id(png: &[u8]) -> u64 {
    let digest = Sha256::digest(png);
    let mut id = [0u8; 8];
    id.copy_from_slice(&digest[..8]);
    u64::from_le_bytes(id)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn normalized(offset: f64, extent: f64) -> u16 {
    if extent <= 1.0 || offset.is_nan() {
        return 0;
    }
    let scaled = (offset / (extent - 1.0) * NORMALIZED_MAX)
        .round()
        .clamp(0.0, NORMALIZED_MAX);
    scaled as u16
}

fn width_as_f64(width: usize) -> f64 {
    u32::try_from(width).map_or(f64::MAX, f64::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Bounds = Bounds {
        x: 0.0,
        y: 0.0,
        w: 2056.0,
        h: 1329.0,
    };
    const RIGHT: Bounds = Bounds {
        x: 2056.0,
        y: 100.0,
        w: 1920.0,
        h: 1080.0,
    };

    #[test]
    fn positions_are_normalized_over_the_display() {
        assert_eq!(
            position(1, 0.0, 0.0, MAIN),
            CursorPosition {
                display: 1,
                x: 0,
                y: 0,
                visible: true
            }
        );
        let corner = position(1, 2055.0, 1328.0, MAIN);
        assert_eq!((corner.x, corner.y, corner.visible), (65535, 65535, true));
        let middle = position(2, 2056.0 + 959.5, 100.0 + 539.5, RIGHT);
        assert_eq!((middle.x, middle.y, middle.visible), (32768, 32768, true));
    }

    #[test]
    fn a_pointer_on_another_display_is_hidden_and_clamped() {
        let elsewhere = position(2, 100.0, 50.0, RIGHT);
        assert_eq!((elsewhere.x, elsewhere.y, elsewhere.visible), (0, 0, false));
        let beyond = position(1, 5000.0, 2000.0, MAIN);
        assert_eq!((beyond.x, beyond.y, beyond.visible), (65535, 65535, false));
    }

    #[test]
    fn the_smallest_representation_covering_the_backing_scale_is_chosen() {
        let widths = [28, 56, 140, 280];
        assert_eq!(pick_representation(&widths, 56.0), Some(1));
        assert_eq!(pick_representation(&widths, 28.0), Some(0));
        assert_eq!(pick_representation(&widths, 84.0), Some(2));
        assert_eq!(pick_representation(&widths, 1000.0), Some(3));
        assert_eq!(pick_representation(&[], 56.0), None);
    }

    #[test]
    fn a_shape_is_reported_once_until_it_changes() {
        let mut tracker = CursorTracker::default();
        assert!(tracker.shape_changed(7));
        assert!(!tracker.shape_changed(7));
        assert!(tracker.shape_changed(8));
        assert!(tracker.shape_changed(7));
    }

    #[test]
    fn a_position_is_reported_once_until_it_moves() {
        let mut tracker = CursorTracker::default();
        let at = |x| CursorPosition {
            display: 1,
            x,
            y: 0,
            visible: true,
        };
        assert!(tracker.moved(at(1)));
        assert!(!tracker.moved(at(1)));
        assert!(tracker.moved(at(2)));
        assert!(tracker.moved(CursorPosition {
            visible: false,
            ..at(2)
        }));
    }

    #[test]
    fn fingerprints_follow_pixels_and_hotspot() {
        let pixels = [1, 2, 3, 4];
        assert_eq!(fingerprint((1, 1), 1, &pixels), fingerprint((1, 1), 1, &pixels));
        assert_ne!(fingerprint((1, 1), 1, &pixels), fingerprint((2, 1), 1, &pixels));
        assert_ne!(
            fingerprint((1, 1), 1, &pixels),
            fingerprint((1, 1), 1, &[1, 2, 3, 5])
        );
    }

    #[test]
    fn shape_ids_are_the_leading_bytes_of_the_png_digest() {
        assert_eq!(
            shape_id(b""),
            u64::from_le_bytes([0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14])
        );
        assert_ne!(shape_id(b"a"), shape_id(b"b"));
    }
}
