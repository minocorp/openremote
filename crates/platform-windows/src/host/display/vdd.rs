use std::time::{Duration, Instant};

const HARDWARE_ID: &str = r"Root\MttVDD";
const RELOAD_COOLDOWN: Duration = Duration::from_secs(3);

pub(crate) fn set_display_count(count: u32) -> Vec<u8> {
    format!("SETDISPLAYCOUNT {count}")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect()
}

pub(crate) fn names_the_driver(hardware_ids: &[u16]) -> bool {
    hardware_ids
        .split(|&unit| unit == 0)
        .filter(|id| !id.is_empty())
        .any(|id| String::from_utf16_lossy(id).eq_ignore_ascii_case(HARDWARE_ID))
}

pub(crate) fn appeared(before: &[u32], after: &[u32]) -> Option<u32> {
    if after.len() <= before.len() {
        return None;
    }
    after.iter().copied().filter(|id| !before.contains(id)).max()
}

pub(crate) fn wait_before_reload(last_reload: Option<Instant>, now: Instant) -> Duration {
    last_reload.map_or(Duration::ZERO, |last| {
        (last + RELOAD_COOLDOWN).saturating_duration_since(now)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn multi_sz(ids: &[&str]) -> Vec<u16> {
        ids.iter()
            .flat_map(|id| id.encode_utf16().chain([0]))
            .chain([0])
            .collect()
    }

    #[test]
    fn the_display_count_command_is_utf16_text_without_a_terminator() {
        let expected: Vec<u8> = "SETDISPLAYCOUNT 2".bytes().flat_map(|byte| [byte, 0]).collect();

        assert_eq!(set_display_count(2), expected);
    }

    #[test]
    fn the_largest_display_count_fits_the_driver_read_buffer() {
        assert!(set_display_count(u32::MAX).len() <= 127 * 2);
    }

    #[test]
    fn the_driver_adapter_is_recognised_by_its_hardware_id() {
        let cases = [
            (multi_sz(&[r"Root\MttVDD"]), true),
            (multi_sz(&[r"ROOT\MTTVDD"]), true),
            (multi_sz(&[r"PCI\VEN_1002&DEV_73BF", r"Root\MttVDD"]), true),
            (multi_sz(&[r"PCI\VEN_1002&DEV_73BF"]), false),
            (multi_sz(&[r"Root\MttVDD2"]), false),
            (Vec::new(), false),
        ];
        for (ids, expected) in cases {
            assert_eq!(
                names_the_driver(&ids),
                expected,
                "{}",
                String::from_utf16_lossy(&ids)
            );
        }
    }

    #[test]
    fn a_new_display_is_one_that_was_not_there_before() {
        let cases: [(&[u32], &[u32], Option<u32>); 6] = [
            (&[1], &[1, 2], Some(2)),
            (&[], &[3], Some(3)),
            (&[1, 2], &[1, 2], None),
            (&[1, 2], &[1], None),
            (&[2], &[3, 4], Some(4)),
            (&[1, 2], &[1, 3], None),
        ];
        for (before, after, expected) in cases {
            assert_eq!(appeared(before, after), expected, "{before:?} -> {after:?}");
        }
    }

    #[test]
    fn reloads_are_spaced_three_seconds_apart() {
        let start = Instant::now();
        let cases = [
            (None, start, Duration::ZERO),
            (Some(start), start, Duration::from_secs(3)),
            (
                Some(start),
                start + Duration::from_secs(1),
                Duration::from_secs(2),
            ),
            (Some(start), start + Duration::from_secs(5), Duration::ZERO),
        ];
        for (last, now, expected) in cases {
            assert_eq!(wait_before_reload(last, now), expected);
        }
    }
}
