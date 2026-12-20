use std::{fs, path::Path};

use openremote_media::{Chroma, Codec, CodecCaps, DecodeCap, EncodeCap, Size, bitstream::RECORDED};
use serde::{Deserialize, Serialize};

use crate::{
    decoder::{Decoder, output_pixel_format},
    system,
};

const HEVC_DECODE_MAX: Size = Size::new(8192, 4320);
const H264_DECODE_MAX: Size = Size::new(4096, 2304);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) codec: Codec,
    pub(crate) chroma: Chroma,
    pub(crate) bit_depth: u8,
}

pub fn codec_caps(cache: &Path) -> CodecCaps {
    let probed_with = system::probe_key();
    let cached = fs::read_to_string(cache)
        .ok()
        .and_then(|text| from_cache(&text, &probed_with));
    if let Some(caps) = cached {
        return caps;
    }
    let caps = CodecCaps {
        encode: encode_caps(),
        decode: decode_caps(),
        probed_with,
    };
    if let Err(error) = write_atomically(cache, &to_cache(&caps)) {
        tracing::warn!(%error, path = %cache.display(), "could not cache codec capabilities");
    }
    caps
}

impl Candidate {
    pub(crate) const fn new(codec: Codec, chroma: Chroma, bit_depth: u8) -> Self {
        Self {
            codec,
            chroma,
            bit_depth,
        }
    }

    const fn decode_max(self) -> Size {
        match self.codec {
            Codec::Hevc => HEVC_DECODE_MAX,
            Codec::H264 => H264_DECODE_MAX,
        }
    }
}

fn encode_caps() -> Vec<EncodeCap> {
    #[cfg(target_os = "macos")]
    {
        encode_probe::caps(&encode_probe::TIERS)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

fn decode_caps() -> Vec<DecodeCap> {
    RECORDED
        .iter()
        .filter(|keyframe| {
            let mut decoder = Decoder::new(keyframe.codec, keyframe.chroma, keyframe.bit_depth);
            decoder
                .decode(keyframe.annexb)
                .ok()
                .flatten()
                .is_some_and(|image| {
                    objc2_core_video::CVPixelBufferGetPixelFormatType(image.buffer())
                        == output_pixel_format(keyframe.chroma, keyframe.bit_depth)
                })
        })
        .map(|keyframe| {
            let candidate = Candidate::new(keyframe.codec, keyframe.chroma, keyframe.bit_depth);
            DecodeCap {
                codec: candidate.codec,
                chroma: candidate.chroma,
                bit_depth: candidate.bit_depth,
                max: candidate.decode_max(),
            }
        })
        .collect()
}

#[cfg(target_os = "macos")]
pub(crate) mod encode_probe {
    use std::sync::mpsc;

    use openremote_media::{Chroma, Codec, ColorSpace, EncodeCap, Size, bitstream::SpsFormat};

    use super::Candidate;
    use crate::{
        encoder::{Encoder, EncoderConfig},
        pattern, surface, system,
    };

    pub(crate) const PROBE_FRAMES: usize = 5;
    const FPS_STEPS: [u32; 3] = [120, 60, 30];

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

    pub(crate) const LADDER: [Candidate; 4] = [
        Candidate::new(Codec::Hevc, Chroma::Yuv444, 8),
        Candidate::new(Codec::Hevc, Chroma::Yuv422, 10),
        Candidate::new(Codec::Hevc, Chroma::Yuv420, 8),
        Candidate::new(Codec::H264, Chroma::Yuv420, 8),
    ];
    pub(super) const TIERS: [Size; 3] = [
        Size::new(2560, 1440),
        Size::new(3840, 2160),
        Size::new(5120, 2880),
    ];
    const BITRATE: u32 = 20_000_000;
    const SCROLL: u32 = 18;
    const FRAME_US: u64 = 16_667;

    pub(crate) fn caps(tiers: &[Size]) -> Vec<EncodeCap> {
        LADDER
            .iter()
            .flat_map(|candidate| {
                tiers
                    .iter()
                    .map_while(|tier| {
                        let max_fps = judge(*candidate, &run(*candidate, *tier)?)?;
                        Some(EncodeCap {
                            codec: candidate.codec,
                            chroma: candidate.chroma,
                            bit_depth: candidate.bit_depth,
                            max: *tier,
                            max_fps,
                            ltr: false,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn run(candidate: Candidate, size: Size) -> Option<Vec<Completion>> {
        let config = EncoderConfig {
            codec: candidate.codec,
            chroma: candidate.chroma,
            bit_depth: candidate.bit_depth,
            size,
            fps: 60,
            bitrate: BITRATE,
            color: ColorSpace::Srgb,
        };
        let encoder = Encoder::new(&config).ok()?;
        let images = [0, SCROLL]
            .map(|scroll| {
                let image = surface::new_bgra(size).ok()?;
                surface::write_bgra(&image, |bytes, stride| {
                    pattern::paint_code_screen(bytes, stride, size, scroll);
                })
                .ok()?;
                Some(image)
            })
            .into_iter()
            .collect::<Option<Vec<_>>>()?;
        let (sender, receiver) = mpsc::channel();
        for (frame, image) in (0..PROBE_FRAMES).zip(images.iter().cycle()) {
            let sender = sender.clone();
            let timestamp = u64::try_from(frame).ok()? * FRAME_US;
            encoder
                .encode(image.buffer(), timestamp, frame == 0, move |result| {
                    let completion = result.ok().flatten().map(|sample| Completion {
                        at_us: system::monotonic_us(),
                        format: sample.format,
                    });
                    let _ = sender.send(completion);
                })
                .ok()?;
        }
        encoder.flush().ok()?;
        receiver.try_iter().take(PROBE_FRAMES).collect()
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        const SMALL: Size = Size::new(320, 192);

        fn completions(format: Option<SpsFormat>, interval_us: u64) -> Vec<Completion> {
            (0..PROBE_FRAMES as u64)
                .map(|frame| Completion {
                    at_us: 1_000 + frame * interval_us,
                    format: (frame == 0).then_some(format).flatten(),
                })
                .collect()
        }

        fn format(chroma: Chroma, bit_depth: u8) -> SpsFormat {
            SpsFormat { chroma, bit_depth }
        }

        #[test]
        fn a_candidate_whose_bitstream_reports_another_chroma_is_rejected() {
            let hevc_444 = Candidate::new(Codec::Hevc, Chroma::Yuv444, 8);
            assert_eq!(
                judge(hevc_444, &completions(Some(format(Chroma::Yuv420, 8)), 5_000)),
                None
            );
            assert_eq!(
                judge(hevc_444, &completions(Some(format(Chroma::Yuv444, 10)), 5_000)),
                None
            );
            assert_eq!(judge(hevc_444, &completions(None, 5_000)), None);
            assert_eq!(
                judge(hevc_444, &completions(Some(format(Chroma::Yuv444, 8)), 5_000)),
                Some(120)
            );
        }

        #[test]
        fn a_probe_with_missing_frames_is_rejected() {
            let candidate = Candidate::new(Codec::H264, Chroma::Yuv420, 8);
            let mut short = completions(Some(format(Chroma::Yuv420, 8)), 5_000);
            short.pop();
            assert_eq!(judge(candidate, &short), None);
        }

        #[test]
        fn sustained_rate_rounds_down_to_the_nearest_step() {
            let candidate = Candidate::new(Codec::Hevc, Chroma::Yuv420, 8);
            let rate = |interval_us| {
                judge(
                    candidate,
                    &completions(Some(format(Chroma::Yuv420, 8)), interval_us),
                )
            };
            assert_eq!(rate(8_000), Some(120));
            assert_eq!(rate(8_400), Some(60));
            assert_eq!(rate(16_000), Some(60));
            assert_eq!(rate(17_000), Some(30));
            assert_eq!(rate(34_000), None);
            assert_eq!(rate(0), Some(120));
        }

        #[test]
        fn probing_reports_the_chroma_found_in_each_encoded_bitstream() {
            let caps = caps(&[SMALL]);
            let found: Vec<Candidate> = caps
                .iter()
                .map(|cap| Candidate::new(cap.codec, cap.chroma, cap.bit_depth))
                .collect();
            assert_eq!(found, LADDER.to_vec());
            assert!(
                caps.iter()
                    .all(|cap| cap.max == SMALL && cap.max_fps >= 30 && !cap.ltr)
            );
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Codec")]
enum CodecDef {
    H264,
    Hevc,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Chroma")]
enum ChromaDef {
    Yuv420,
    Yuv422,
    Yuv444,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Size")]
struct SizeDef {
    w: u32,
    h: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "EncodeCap")]
struct EncodeCapDef {
    #[serde(with = "CodecDef")]
    codec: Codec,
    #[serde(with = "ChromaDef")]
    chroma: Chroma,
    bit_depth: u8,
    #[serde(with = "SizeDef")]
    max: Size,
    max_fps: u32,
    ltr: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "DecodeCap")]
struct DecodeCapDef {
    #[serde(with = "CodecDef")]
    codec: Codec,
    #[serde(with = "ChromaDef")]
    chroma: Chroma,
    bit_depth: u8,
    #[serde(with = "SizeDef")]
    max: Size,
}

#[derive(Serialize, Deserialize)]
struct CachedEncode(#[serde(with = "EncodeCapDef")] EncodeCap);

#[derive(Serialize, Deserialize)]
struct CachedDecode(#[serde(with = "DecodeCapDef")] DecodeCap);

#[derive(Serialize, Deserialize)]
struct CacheFile {
    probed_with: String,
    encode: Vec<CachedEncode>,
    decode: Vec<CachedDecode>,
}

fn to_cache(caps: &CodecCaps) -> String {
    let file = CacheFile {
        probed_with: caps.probed_with.clone(),
        encode: caps.encode.iter().copied().map(CachedEncode).collect(),
        decode: caps.decode.iter().copied().map(CachedDecode).collect(),
    };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

fn from_cache(text: &str, probed_with: &str) -> Option<CodecCaps> {
    let file: CacheFile = serde_json::from_str(text).ok()?;
    (file.probed_with == probed_with).then(|| CodecCaps {
        encode: file.encode.into_iter().map(|cap| cap.0).collect(),
        decode: file.decode.into_iter().map(|cap| cap.0).collect(),
        probed_with: file.probed_with,
    })
}

fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = path.with_extension("partial");
    fs::write(&staged, text)?;
    fs::rename(&staged, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_caps() -> CodecCaps {
        CodecCaps {
            encode: vec![EncodeCap {
                codec: Codec::Hevc,
                chroma: Chroma::Yuv444,
                bit_depth: 8,
                max: Size::new(5120, 2880),
                max_fps: 60,
                ltr: false,
            }],
            decode: vec![DecodeCap {
                codec: Codec::H264,
                chroma: Chroma::Yuv420,
                bit_depth: 8,
                max: H264_DECODE_MAX,
            }],
            probed_with: "Apple M0 / 1A1".to_owned(),
        }
    }

    #[test]
    fn the_cache_returns_what_was_stored_for_the_same_machine() {
        let caps = sample_caps();
        assert_eq!(from_cache(&to_cache(&caps), "Apple M0 / 1A1"), Some(caps));
    }

    #[test]
    fn the_cache_is_ignored_after_a_chip_or_os_change() {
        assert_eq!(from_cache(&to_cache(&sample_caps()), "Apple M0 / 1A2"), None);
        assert_eq!(from_cache("not json", "Apple M0 / 1A1"), None);
    }

    #[test]
    fn a_second_lookup_reads_the_cache_file_instead_of_probing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("caps").join("codec-caps.json");
        let mut caps = sample_caps();
        caps.probed_with = system::probe_key();
        write_atomically(&path, &to_cache(&caps)).unwrap();
        assert_eq!(codec_caps(&path), caps);
        assert!(!path.with_extension("partial").exists());
    }

    #[test]
    fn every_recorded_keyframe_decodes_on_this_machine() {
        let decode = decode_caps();
        assert_eq!(decode.len(), RECORDED.len());
        assert!(decode.iter().all(|cap| cap.max.fits_within(HEVC_DECODE_MAX)));
    }
}
