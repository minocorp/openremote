use openremote_media::RepeatPolicy;

const MAX_DELAY_SETTING: u32 = 3;
const MAX_SPEED_SETTING: u32 = 31;
const DELAY_STEP_MS: u32 = 250;

pub(crate) fn repeat_policy(delay_setting: u32, speed_setting: u32) -> RepeatPolicy {
    RepeatPolicy::HostGenerates {
        delay_ms: (delay_setting.min(MAX_DELAY_SETTING) + 1) * DELAY_STEP_MS,
        interval_ms: interval_ms(speed_setting.min(MAX_SPEED_SETTING)),
    }
}

fn interval_ms(speed_setting: u32) -> u32 {
    let tenths_of_repeats_per_second = 25 + speed_setting * 275 / MAX_SPEED_SETTING;
    (10_000 + tenths_of_repeats_per_second / 2) / tenths_of_repeats_per_second
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(delay_ms: u32, interval_ms: u32) -> RepeatPolicy {
        RepeatPolicy::HostGenerates {
            delay_ms,
            interval_ms,
        }
    }

    #[test]
    fn windows_keyboard_settings_become_the_repeat_the_core_generates() {
        let cases = [
            ((0, 0), policy(250, 400)),
            ((1, 31), policy(500, 33)),
            ((3, 31), policy(1000, 33)),
            ((2, 15), policy(750, 63)),
            ((9, 99), policy(1000, 33)),
        ];
        for ((delay, speed), expected) in cases {
            assert_eq!(repeat_policy(delay, speed), expected, "{delay} {speed}");
        }
    }
}
