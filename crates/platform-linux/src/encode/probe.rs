use openremote_media::{Chroma, Codec, ColorSpace, EncodeCap, Size, bitstream::SpsFormat};

use super::{EncoderConfig, choice::Backend};
use crate::frame::{Memory, XRGB8888};

pub(super) const PROBE_FRAMES: usize = 5;
const FPS_STEPS: [u32; 3] = [120, 60, 30];
const PROBE_FPS: u32 = 60;
const PROBE_BITRATE: u32 = 20_000_000;
const BIT_DEPTH: u8 = 8;
const TIERS: [Size; 3] = [
    Size::new(2560, 1440),
    Size::new(3840, 2160),
    Size::new(5120, 2880),
];
const PATTERN_CELL: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Candidate {
    pub(super) codec: Codec,
    pub(super) chroma: Chroma,
}

pub(super) const LADDER: [Candidate; 3] = [
    Candidate {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
    },
    Candidate {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv420,
    },
    Candidate {
        codec: Codec::H264,
        chroma: Chroma::Yuv420,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Completion {
    pub(super) at_us: u64,
    pub(super) format: SpsFormat,
}

pub(super) fn judge(candidate: Candidate, completions: &[Completion]) -> Option<u32> {
    let wanted = SpsFormat {
        chroma: candidate.chroma,
        bit_depth: BIT_DEPTH,
    };
    if completions.len() != PROBE_FRAMES || completions.iter().any(|completion| completion.format != wanted) {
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

pub(super) fn caps_with<F>(backends: &[Backend], mut run: F) -> Vec<EncodeCap>
where
    F: FnMut(&Backend, Candidate, Size) -> Option<Vec<Completion>>,
{
    LADDER
        .iter()
        .flat_map(|candidate| {
            TIERS
                .iter()
                .map_while(|tier| {
                    let max_fps = backends
                        .iter()
                        .find_map(|backend| judge(*candidate, &run(backend, *candidate, *tier)?))?;
                    Some(EncodeCap {
                        codec: candidate.codec,
                        chroma: candidate.chroma,
                        bit_depth: BIT_DEPTH,
                        max: *tier,
                        max_fps,
                        ltr: false,
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

pub(super) const fn probe_config(candidate: Candidate, size: Size) -> EncoderConfig {
    EncoderConfig {
        codec: candidate.codec,
        chroma: candidate.chroma,
        bit_depth: BIT_DEPTH,
        size,
        fps: PROBE_FPS,
        bitrate: PROBE_BITRATE,
        color: ColorSpace::Srgb,
    }
}

pub(super) fn pattern(size: Size) -> Memory {
    let stride = size.w.saturating_mul(4);
    let mut data =
        Vec::with_capacity(usize::try_from(stride).unwrap_or(0) * usize::try_from(size.h).unwrap_or(0));
    for y in 0..size.h {
        for x in 0..size.w {
            let cell = (x / PATTERN_CELL) ^ (y / PATTERN_CELL);
            let shade = u8::try_from(cell.wrapping_mul(37) % 256).unwrap_or(0);
            data.extend_from_slice(&[shade, shade.wrapping_add(80), 255 - shade, 0xff]);
        }
    }
    Memory {
        size,
        fourcc: XRGB8888,
        stride,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::choice::RenderNode;

    const WANTED_444: SpsFormat = SpsFormat {
        chroma: Chroma::Yuv444,
        bit_depth: 8,
    };
    const WANTED_420: SpsFormat = SpsFormat {
        chroma: Chroma::Yuv420,
        bit_depth: 8,
    };

    fn completions(format: SpsFormat, interval_us: u64) -> Vec<Completion> {
        (0..u64::try_from(PROBE_FRAMES).unwrap())
            .map(|frame| Completion {
                at_us: 1_000 + frame * interval_us,
                format,
            })
            .collect()
    }

    fn backend(node: &str) -> Backend {
        Backend::Vaapi(RenderNode {
            path: format!("/dev/dri/{node}").into(),
            card: None,
            driver: "i915".to_owned(),
            pci_address: "0000:00:02.0".to_owned(),
            pci_id: "8086:46a6".to_owned(),
        })
    }

    #[test]
    fn every_rung_of_the_ladder_is_a_format_the_parameter_set_writer_can_describe() {
        for candidate in LADDER {
            let format = SpsFormat {
                chroma: candidate.chroma,
                bit_depth: BIT_DEPTH,
            };
            assert!(format.writable(), "{candidate:?}");
        }
    }

    #[test]
    fn the_sustained_rate_is_rounded_down_to_a_step() {
        let hevc_444 = LADDER[0];
        assert_eq!(judge(hevc_444, &completions(WANTED_444, 8_000)), Some(120));
        assert_eq!(judge(hevc_444, &completions(WANTED_444, 15_000)), Some(60));
        assert_eq!(judge(hevc_444, &completions(WANTED_444, 30_000)), Some(30));
        assert_eq!(judge(hevc_444, &completions(WANTED_444, 40_000)), None);
    }

    #[test]
    fn a_driver_that_silently_gives_another_chroma_fails_the_candidate() {
        assert_eq!(judge(LADDER[0], &completions(WANTED_420, 8_000)), None);
        let mut mixed = completions(WANTED_444, 8_000);
        mixed[3].format = WANTED_420;
        assert_eq!(judge(LADDER[0], &mixed), None);
    }

    #[test]
    fn missing_frames_fail_the_candidate() {
        assert_eq!(judge(LADDER[1], &completions(WANTED_420, 8_000)[..4]), None);
        assert_eq!(judge(LADDER[1], &[]), None);
    }

    #[test]
    fn every_tier_that_passes_becomes_a_cap_and_the_first_failure_ends_the_candidate() {
        let backends = [backend("renderD128")];
        let caps = caps_with(&backends, |_, candidate, size| {
            let format = SpsFormat {
                chroma: candidate.chroma,
                bit_depth: 8,
            };
            match (candidate.chroma, size.w) {
                (Chroma::Yuv444, _) | (_, 5120) => None,
                (_, 3840) => Some(completions(format, 16_000)),
                _ => Some(completions(format, 8_000)),
            }
        });
        assert_eq!(caps.len(), 4);
        assert!(
            caps.iter()
                .all(|cap| cap.chroma == Chroma::Yuv420 && !cap.ltr && cap.bit_depth == 8)
        );
        assert_eq!(
            caps.iter()
                .map(|cap| (cap.codec, cap.max.w, cap.max_fps))
                .collect::<Vec<_>>(),
            vec![
                (Codec::Hevc, 2560, 120),
                (Codec::Hevc, 3840, 60),
                (Codec::H264, 2560, 120),
                (Codec::H264, 3840, 60),
            ]
        );
    }

    #[test]
    fn a_later_backend_fills_in_what_the_first_cannot_do() {
        let backends = [backend("renderD128"), backend("renderD129")];
        let caps = caps_with(&backends, |used, candidate, size| {
            let format = SpsFormat {
                chroma: candidate.chroma,
                bit_depth: 8,
            };
            let second = used.node().path.ends_with("renderD129");
            (second && candidate.codec == Codec::H264 && size.w == 2560).then(|| completions(format, 8_000))
        });
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].codec, Codec::H264);
    }

    #[test]
    fn no_backend_means_no_caps() {
        assert_eq!(caps_with(&[], |_, _, _| None).len(), 0);
    }

    #[test]
    fn the_probe_pattern_fills_the_whole_frame_with_edges() {
        let frame = pattern(Size::new(32, 16));
        assert_eq!(frame.data.len(), 32 * 16 * 4);
        assert_eq!(frame.stride, 128);
        assert!(frame.data.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0xff));
        assert_ne!(
            frame.data[0..4],
            frame.data[PATTERN_CELL as usize * 4..PATTERN_CELL as usize * 4 + 4]
        );
    }

    #[test]
    fn probe_configs_use_the_tier_at_sixty_frames() {
        let config = probe_config(LADDER[2], Size::new(2560, 1440));
        assert_eq!(config.fps, 60);
        assert_eq!(config.codec, Codec::H264);
        assert_eq!(config.bit_depth, 8);
    }
}
