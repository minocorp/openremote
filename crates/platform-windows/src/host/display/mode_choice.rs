#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mode {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) refresh_millihz: u32,
}

const UNSPECIFIED_REFRESH_MILLIHZ: u32 = 60_000;
const ASPECT_TOLERANCE_PERCENT: u64 = 1;

pub(crate) fn closest(requested: Mode, supported: &[Mode]) -> Option<Mode> {
    let requested = Mode {
        refresh_millihz: match requested.refresh_millihz {
            0 => UNSPECIFIED_REFRESH_MILLIHZ,
            refresh => refresh,
        },
        ..requested
    };
    supported
        .iter()
        .copied()
        .min_by_key(|candidate| distance(requested, *candidate))
}

fn distance(requested: Mode, candidate: Mode) -> (bool, u64, u32) {
    (
        !same_aspect(requested, candidate),
        area(requested).abs_diff(area(candidate)),
        requested.refresh_millihz.abs_diff(candidate.refresh_millihz),
    )
}

fn same_aspect(left: Mode, right: Mode) -> bool {
    let crossed_left = u64::from(left.width) * u64::from(right.height);
    let crossed_right = u64::from(right.width) * u64::from(left.height);
    crossed_left.abs_diff(crossed_right) * 100 <= crossed_left.max(crossed_right) * ASPECT_TOLERANCE_PERCENT
}

fn area(mode: Mode) -> u64 {
    u64::from(mode.width) * u64::from(mode.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(width: u32, height: u32, hertz: u32) -> Mode {
        Mode {
            width,
            height,
            refresh_millihz: hertz * 1000,
        }
    }

    #[test]
    fn the_closest_mode_keeps_the_aspect_then_the_area_then_the_refresh_rate() {
        let supported = [
            mode(1280, 1024, 60),
            mode(1920, 1080, 60),
            mode(1920, 1080, 144),
            mode(2560, 1440, 60),
            mode(1920, 1200, 60),
            mode(3840, 2160, 60),
            mode(1366, 768, 60),
        ];
        let cases = [
            ("an exact match wins", mode(1920, 1080, 60), mode(1920, 1080, 60)),
            (
                "the refresh rate breaks a tie",
                mode(1920, 1080, 120),
                mode(1920, 1080, 144),
            ),
            (
                "the same aspect beats a nearer area",
                mode(1680, 1050, 60),
                mode(1920, 1200, 60),
            ),
            (
                "the nearest area wins within an aspect",
                mode(2400, 1350, 60),
                mode(2560, 1440, 60),
            ),
            (
                "a larger request picks the largest of its aspect",
                mode(7680, 4320, 60),
                mode(3840, 2160, 60),
            ),
            (
                "without a matching aspect the nearest area wins",
                mode(1000, 1000, 60),
                mode(1366, 768, 60),
            ),
        ];
        for (case, requested, expected) in cases {
            assert_eq!(closest(requested, &supported), Some(expected), "{case}");
        }
    }

    #[test]
    fn an_aspect_within_one_percent_counts_as_the_same() {
        let supported = [mode(1280, 1024, 60), mode(1920, 1080, 60)];

        assert_eq!(
            closest(mode(1366, 768, 60), &supported),
            Some(mode(1920, 1080, 60))
        );
    }

    #[test]
    fn an_unspecified_refresh_rate_prefers_sixty_hertz() {
        let supported = [mode(1920, 1080, 30), mode(1920, 1080, 60), mode(1920, 1080, 144)];

        assert_eq!(
            closest(mode(1920, 1080, 0), &supported),
            Some(mode(1920, 1080, 60))
        );
    }

    #[test]
    fn nothing_is_chosen_from_an_empty_list() {
        assert_eq!(closest(mode(1920, 1080, 60), &[]), None);
    }
}
