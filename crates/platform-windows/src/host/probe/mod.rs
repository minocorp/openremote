mod cache;
pub(crate) mod pattern;
#[cfg(windows)]
mod run;

use openremote_media::{Chroma, Codec, bitstream::SpsFormat};

#[cfg(windows)]
pub(crate) use run::codec_caps;

pub(crate) const PROBE_FRAMES: usize = 5;
const FPS_STEPS: [u32; 3] = [120, 60, 30];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) codec: Codec,
    pub(crate) chroma: Chroma,
    pub(crate) bit_depth: u8,
}

impl Candidate {
    pub(crate) const fn new(codec: Codec, chroma: Chroma, bit_depth: u8) -> Self {
        Self {
            codec,
            chroma,
            bit_depth,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Completion {
    pub(crate) at_us: u64,
    pub(crate) format: Option<SpsFormat>,
}

pub(crate) fn judge(candidate: Candidate, completions: &[Completion]) -> Option<u32> {
    let first = completions.first()?;
    let wanted = SpsFormat {
        chroma: candidate.chroma,
        bit_depth: candidate.bit_depth,
    };
    if completions.len() != PROBE_FRAMES || first.format != Some(wanted) {
        return None;
    }
    sustained_fps(completions)
}

fn sustained_fps(completions: &[Completion]) -> Option<u32> {
    let first = completions.first()?.at_us;
    let last = completions.last()?.at_us;
    let intervals = u64::try_from(completions.len().checked_sub(1)?).ok()?;
    let measured = intervals.checked_mul(1_000_000)? / last.saturating_sub(first).max(1);
    FPS_STEPS.into_iter().find(|step| u64::from(*step) <= measured)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn completions(format: Option<SpsFormat>, interval_us: u64) -> Vec<Completion> {
        (0..PROBE_FRAMES as u64)
            .map(|frame| Completion {
                at_us: 1_000 + frame * interval_us,
                format: (frame == 0).then_some(format).flatten(),
            })
            .collect()
    }

    const fn format(chroma: Chroma, bit_depth: u8) -> SpsFormat {
        SpsFormat { chroma, bit_depth }
    }

    #[test]
    fn a_candidate_whose_bitstream_reports_another_chroma_is_rejected() {
        let hevc_444 = Candidate::new(Codec::Hevc, Chroma::Yuv444, 8);
        let cases = [
            (Some(format(Chroma::Yuv420, 8)), None),
            (Some(format(Chroma::Yuv444, 10)), None),
            (None, None),
            (Some(format(Chroma::Yuv444, 8)), Some(120)),
        ];
        for (found, judged) in cases {
            assert_eq!(judge(hevc_444, &completions(found, 5_000)), judged, "{found:?}");
        }
    }

    #[test]
    fn a_probe_with_missing_frames_is_rejected() {
        let candidate = Candidate::new(Codec::H264, Chroma::Yuv420, 8);
        let mut short = completions(Some(format(Chroma::Yuv420, 8)), 5_000);
        short.pop();
        assert_eq!(judge(candidate, &short), None);
    }

    #[test]
    fn the_sustained_rate_rounds_down_to_the_nearest_step() {
        let candidate = Candidate::new(Codec::Hevc, Chroma::Yuv420, 8);
        let cases = [
            (8_000, Some(120)),
            (8_400, Some(60)),
            (16_000, Some(60)),
            (17_000, Some(30)),
            (34_000, None),
            (0, Some(120)),
        ];
        for (interval_us, fps) in cases {
            assert_eq!(
                judge(
                    candidate,
                    &completions(Some(format(Chroma::Yuv420, 8)), interval_us)
                ),
                fps,
                "{interval_us}"
            );
        }
    }
}
