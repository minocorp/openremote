use super::RateAction;

const MIN_FPS: u32 = 30;
const BITS_PER_HUNDRED_PIXELS: u64 = 1;
const HEADROOM_US: u64 = 3_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scale {
    Full,
    ThreeQuarters,
    Half,
}

impl Scale {
    pub const fn milli(self) -> u32 {
        match self {
            Self::Full => 1_000,
            Self::ThreeQuarters => 750,
            Self::Half => 500,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Quality {
    pub fps: u32,
    pub scale: Scale,
}

#[derive(Debug)]
pub(crate) struct Ladder {
    pixels: u64,
    steps: Vec<Quality>,
    level: usize,
    headroom_since_us: Option<u64>,
}

impl Ladder {
    pub(crate) fn new(width: u32, height: u32, max_fps: u32, target_bps: u64) -> Self {
        let mut ladder = Self {
            pixels: u64::from(width) * u64::from(height),
            steps: steps(max_fps),
            level: 0,
            headroom_since_us: None,
        };
        ladder.level = ladder.fitting_level(0, target_bps);
        ladder
    }

    pub(crate) fn quality(&self) -> Quality {
        self.steps[self.level]
    }

    pub(crate) fn evaluate(&mut self, now_us: u64, target_bps: u64, out: &mut Vec<RateAction>) {
        let before = self.quality();
        if self.min_bps(self.level) > target_bps {
            self.level = self.fitting_level(self.level, target_bps);
            self.headroom_since_us = None;
        } else if self.level > 0 && self.min_bps(self.level - 1) <= target_bps {
            let since_us = *self.headroom_since_us.get_or_insert(now_us);
            if now_us >= since_us + HEADROOM_US {
                self.level -= 1;
                self.headroom_since_us = None;
            }
        } else {
            self.headroom_since_us = None;
        }
        self.announce(before, out);
    }

    pub(crate) fn step_down(&mut self, out: &mut Vec<RateAction>) {
        let before = self.quality();
        self.level = (self.level + 1).min(self.steps.len() - 1);
        self.headroom_since_us = None;
        self.announce(before, out);
    }

    pub(crate) fn deadline(&self) -> Option<u64> {
        self.headroom_since_us.map(|since_us| since_us + HEADROOM_US)
    }

    fn min_bps(&self, level: usize) -> u64 {
        let quality = self.steps[level];
        let milli = u64::from(quality.scale.milli());
        self.pixels * milli * milli * u64::from(quality.fps) * BITS_PER_HUNDRED_PIXELS / 100_000_000
    }

    fn fitting_level(&self, from: usize, target_bps: u64) -> usize {
        (from..self.steps.len())
            .find(|&level| self.min_bps(level) <= target_bps)
            .unwrap_or(self.steps.len() - 1)
    }

    fn announce(&self, before: Quality, out: &mut Vec<RateAction>) {
        let after = self.quality();
        if after.fps != before.fps {
            out.push(RateAction::SetFps(after.fps));
        }
        if after.scale != before.scale {
            out.push(RateAction::SetScale(after.scale));
        }
    }
}

fn steps(max_fps: u32) -> Vec<Quality> {
    let mut fps = max_fps;
    let mut steps = vec![Quality {
        fps,
        scale: Scale::Full,
    }];
    while fps > MIN_FPS {
        fps = (fps / 2).max(MIN_FPS);
        steps.push(Quality {
            fps,
            scale: Scale::Full,
        });
    }
    steps.extend([Scale::ThreeQuarters, Scale::Half].map(|scale| Quality { fps, scale }));
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 1920;
    const H: u32 = 1080;

    #[test]
    fn frame_rates_halve_down_to_thirty_before_the_resolution_shrinks() {
        let fps = |max| {
            steps(max)
                .iter()
                .map(|quality| (quality.fps, quality.scale.milli()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            fps(120),
            vec![(120, 1000), (60, 1000), (30, 1000), (30, 750), (30, 500)]
        );
        assert_eq!(
            fps(144),
            vec![
                (144, 1000),
                (72, 1000),
                (36, 1000),
                (30, 1000),
                (30, 750),
                (30, 500)
            ]
        );
        assert_eq!(fps(60), vec![(60, 1000), (30, 1000), (30, 750), (30, 500)]);
        assert_eq!(fps(30), vec![(30, 1000), (30, 750), (30, 500)]);
        assert_eq!(fps(24), vec![(24, 1000), (24, 750), (24, 500)]);
    }

    #[test]
    fn each_setting_needs_a_hundredth_of_a_bit_per_pixel() {
        let ladder = Ladder::new(W, H, 60, u64::MAX);
        let minimums: Vec<u64> = (0..4).map(|level| ladder.min_bps(level)).collect();
        assert_eq!(minimums, vec![1_244_160, 622_080, 349_920, 155_520]);
    }

    #[test]
    fn a_falling_target_steps_down_through_fps_then_scale() {
        let mut ladder = Ladder::new(W, H, 60, 10_000_000);
        let mut out = Vec::new();
        let cases = [
            (2_000_000, vec![]),
            (1_000_000, vec![RateAction::SetFps(30)]),
            (400_000, vec![RateAction::SetScale(Scale::ThreeQuarters)]),
            (100_000, vec![RateAction::SetScale(Scale::Half)]),
            (50_000, vec![]),
        ];
        for (target, expected) in cases {
            ladder.evaluate(0, target, &mut out);
            assert_eq!(std::mem::take(&mut out), expected, "target {target}");
        }
    }

    #[test]
    fn a_large_drop_jumps_straight_to_the_fitting_setting() {
        let mut ladder = Ladder::new(W, H, 60, 10_000_000);
        let mut out = Vec::new();
        ladder.evaluate(0, 200_000, &mut out);
        assert_eq!(
            out,
            vec![RateAction::SetFps(30), RateAction::SetScale(Scale::Half)]
        );
    }

    #[test]
    fn stepping_up_waits_for_three_seconds_of_headroom_per_step() {
        let mut ladder = Ladder::new(W, H, 60, 100_000);
        assert_eq!(
            ladder.quality(),
            Quality {
                fps: 30,
                scale: Scale::Half
            }
        );
        let mut out = Vec::new();
        ladder.evaluate(0, 5_000_000, &mut out);
        assert_eq!(ladder.deadline(), Some(HEADROOM_US));
        ladder.evaluate(HEADROOM_US - 1, 5_000_000, &mut out);
        assert_eq!(out, Vec::new());
        ladder.evaluate(HEADROOM_US, 5_000_000, &mut out);
        assert_eq!(out, vec![RateAction::SetScale(Scale::ThreeQuarters)]);
        out.clear();
        ladder.evaluate(HEADROOM_US + 1, 5_000_000, &mut out);
        ladder.evaluate(2 * HEADROOM_US, 5_000_000, &mut out);
        assert_eq!(out, Vec::new());
        ladder.evaluate(2 * HEADROOM_US + 1, 5_000_000, &mut out);
        assert_eq!(out, vec![RateAction::SetScale(Scale::Full)]);
    }

    #[test]
    fn headroom_must_be_continuous() {
        let mut ladder = Ladder::new(W, H, 60, 1_000_000);
        let mut out = Vec::new();
        ladder.evaluate(0, 2_000_000, &mut out);
        ladder.evaluate(2_000_000, 1_000_000, &mut out);
        assert_eq!(ladder.deadline(), None);
        ladder.evaluate(2_500_000, 2_000_000, &mut out);
        ladder.evaluate(5_000_000, 2_000_000, &mut out);
        assert_eq!(out, Vec::new());
        ladder.evaluate(5_500_000, 2_000_000, &mut out);
        assert_eq!(out, vec![RateAction::SetFps(60)]);
    }

    #[test]
    fn a_decode_backlog_steps_down_from_the_frame_rate_and_restarts_the_headroom_clock() {
        let mut ladder = Ladder::new(W, H, 60, 50_000_000);
        let mut out = Vec::new();
        ladder.evaluate(0, 50_000_000, &mut out);
        ladder.step_down(&mut out);
        assert_eq!(out, vec![RateAction::SetFps(30)]);
        out.clear();
        ladder.step_down(&mut out);
        ladder.step_down(&mut out);
        ladder.step_down(&mut out);
        assert_eq!(
            out,
            vec![
                RateAction::SetScale(Scale::ThreeQuarters),
                RateAction::SetScale(Scale::Half)
            ]
        );
        assert_eq!(ladder.deadline(), None);
    }
}
