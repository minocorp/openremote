use openremote_media::Bytes;
use serde::{Deserialize, Serialize};

const FORMAT: u32 = 1;
const REFRESH_TOLERANCE_MILLIHZ: u32 = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Layout {
    pub(crate) format: u32,
    pub(crate) displays: Vec<SavedDisplay>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedDisplay {
    pub(crate) identity: Identity,
    pub(crate) origin: (i32, i32),
    pub(crate) mode: ModeKey,
    pub(crate) mirrors: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Identity {
    pub(crate) native: u32,
    pub(crate) vendor: u32,
    pub(crate) model: u32,
    pub(crate) serial: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ModeKey {
    pub(crate) pixel: (u32, u32),
    pub(crate) points: (u32, u32),
    pub(crate) refresh_millihz: u32,
    pub(crate) io_mode: i32,
}

impl Layout {
    pub(crate) const fn new(displays: Vec<SavedDisplay>) -> Self {
        Self {
            format: FORMAT,
            displays,
        }
    }

    pub(crate) fn encode(&self) -> Bytes {
        Bytes::from(serde_json::to_vec(self).unwrap_or_default())
    }

    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice::<Self>(bytes)
            .ok()
            .filter(|layout| layout.format == FORMAT)
    }

    pub(crate) fn master_of(&self, saved: &SavedDisplay, pairs: &[(usize, usize)], online: &[u32]) -> u32 {
        let Some(master) = saved.mirrors else {
            return 0;
        };
        self.displays
            .iter()
            .position(|display| display.identity.native == master)
            .and_then(|index| pairs.iter().find(|(saved, _)| *saved == index))
            .and_then(|&(_, current)| online.get(current).copied())
            .unwrap_or(0)
    }
}

pub(crate) fn pair(saved: &[Identity], current: &[Identity]) -> Vec<(usize, usize)> {
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let same_hardware = |a: &Identity, b: &Identity| {
        a.serial != 0 && (a.vendor, a.model, a.serial) == (b.vendor, b.model, b.serial)
    };
    let same_slot =
        |a: &Identity, b: &Identity| (a.native, a.vendor, a.model) == (b.native, b.vendor, b.model);
    for matches in [
        &same_hardware as &dyn Fn(&Identity, &Identity) -> bool,
        &same_slot,
    ] {
        for (saved_index, saved) in saved.iter().enumerate() {
            if pairs.iter().any(|(paired, _)| *paired == saved_index) {
                continue;
            }
            let found = current.iter().enumerate().find(|(current_index, current)| {
                !pairs.iter().any(|(_, paired)| paired == current_index) && matches(saved, current)
            });
            if let Some((current_index, _)) = found {
                pairs.push((saved_index, current_index));
            }
        }
    }
    pairs.sort_unstable();
    pairs
}

pub(crate) fn matching_mode(saved: ModeKey, candidates: &[ModeKey]) -> Option<usize> {
    let same = |candidate: &ModeKey| {
        candidate.pixel == saved.pixel
            && candidate.points == saved.points
            && candidate.refresh_millihz.abs_diff(saved.refresh_millihz) <= REFRESH_TOLERANCE_MILLIHZ
    };
    candidates
        .iter()
        .position(|candidate| same(candidate) && candidate.io_mode == saved.io_mode)
        .or_else(|| candidates.iter().position(same))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILT_IN: Identity = Identity {
        native: 1,
        vendor: 0x610,
        model: 0xa050,
        serial: 0,
    };
    const STUDIO: Identity = Identity {
        native: 2,
        vendor: 0x610,
        model: 0xae22,
        serial: 0x1234,
    };

    fn key(pixel: (u32, u32), points: (u32, u32), refresh_hz: u32, io_mode: i32) -> ModeKey {
        ModeKey {
            pixel,
            points,
            refresh_millihz: refresh_hz * 1000,
            io_mode,
        }
    }

    fn saved(identity: Identity, origin: (i32, i32), mirrors: Option<u32>) -> SavedDisplay {
        SavedDisplay {
            identity,
            origin,
            mode: key((3024, 1964), (1512, 982), 120, 7),
            mirrors,
        }
    }

    #[test]
    fn a_layout_survives_its_bytes() {
        let layout = Layout::new(vec![
            saved(BUILT_IN, (0, 0), None),
            saved(STUDIO, (-2560, 0), None),
        ]);
        assert_eq!(Layout::decode(&layout.encode()), Some(layout));
    }

    #[test]
    fn foreign_or_future_bytes_are_rejected() {
        assert_eq!(Layout::decode(b"not json"), None);
        let mut future = Layout::new(Vec::new());
        future.format = FORMAT + 1;
        assert_eq!(Layout::decode(&future.encode()), None);
    }

    #[test]
    fn displays_pair_by_serial_even_when_their_ids_moved() {
        let moved = Identity { native: 5, ..STUDIO };
        assert_eq!(pair(&[BUILT_IN, STUDIO], &[moved, BUILT_IN]), [(0, 1), (1, 0)]);
    }

    #[test]
    fn displays_without_a_serial_pair_by_id_and_model() {
        let other_model = Identity {
            model: 0xbeef,
            ..BUILT_IN
        };
        assert_eq!(pair(&[BUILT_IN], &[BUILT_IN]), [(0, 0)]);
        assert_eq!(pair(&[BUILT_IN], &[other_model]), []);
    }

    #[test]
    fn a_display_that_is_gone_stays_unpaired() {
        assert_eq!(pair(&[BUILT_IN, STUDIO], &[BUILT_IN]), [(0, 0)]);
    }

    #[test]
    fn each_current_display_pairs_once() {
        let twin = Identity { native: 9, ..STUDIO };
        assert_eq!(pair(&[STUDIO, twin], &[STUDIO]), [(0, 0)]);
    }

    #[test]
    fn the_saved_mode_is_found_by_size_and_refresh_preferring_the_same_mode_id() {
        let wanted = key((3840, 2160), (1920, 1080), 60, 12);
        let candidates = [
            key((3840, 2160), (3840, 2160), 60, 3),
            key((3840, 2160), (1920, 1080), 60, 4),
            key((3840, 2160), (1920, 1080), 60, 12),
        ];
        assert_eq!(matching_mode(wanted, &candidates), Some(2));
        assert_eq!(matching_mode(wanted, &candidates[..2]), Some(1));
        let fractional = key((3840, 2160), (1920, 1080), 0, 4);
        let fractional = ModeKey {
            refresh_millihz: 59_940,
            ..fractional
        };
        assert_eq!(matching_mode(wanted, &[fractional]), Some(0));
        assert_eq!(matching_mode(wanted, &candidates[..1]), None);
    }

    #[test]
    fn a_mirrored_display_finds_its_master_among_the_current_displays() {
        let layout = Layout::new(vec![
            saved(BUILT_IN, (0, 0), None),
            saved(STUDIO, (0, 0), Some(1)),
        ]);
        let pairs = [(0, 1), (1, 0)];
        let online = [42, 7];
        assert_eq!(layout.master_of(&layout.displays[1], &pairs, &online), 7);
        assert_eq!(layout.master_of(&layout.displays[0], &pairs, &online), 0);
        assert_eq!(layout.master_of(&layout.displays[1], &[], &online), 0);
    }
}
