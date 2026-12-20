use openremote_media::{CodecCaps, DecodeCap, EncodeCap, bitstream::SpsFormat};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct CacheFile {
    probed_with: String,
    encode: Vec<EncodeCap>,
    decode: Vec<DecodeCap>,
}

pub(crate) fn to_cache(caps: &CodecCaps) -> String {
    let file = CacheFile {
        probed_with: caps.probed_with.clone(),
        encode: caps.encode.clone(),
        decode: caps.decode.clone(),
    };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

pub(crate) fn from_cache(text: &str, probed_with: &str) -> Option<CodecCaps> {
    let file: CacheFile = serde_json::from_str(text).ok()?;
    (file.probed_with == probed_with).then(|| CodecCaps {
        encode: file.encode.into_iter().filter(writable).collect(),
        decode: file.decode,
        probed_with: file.probed_with,
    })
}

pub(crate) fn writable(cap: &EncodeCap) -> bool {
    SpsFormat {
        chroma: cap.chroma,
        bit_depth: cap.bit_depth,
    }
    .writable()
}

#[cfg(test)]
mod tests {
    use openremote_media::{Chroma, Codec, Size};

    use super::*;

    fn sample() -> CodecCaps {
        CodecCaps {
            encode: vec![EncodeCap {
                codec: Codec::Hevc,
                chroma: Chroma::Yuv444,
                bit_depth: 8,
                max: Size::new(3840, 2160),
                max_fps: 60,
                ltr: true,
            }],
            decode: vec![DecodeCap {
                codec: Codec::H264,
                chroma: Chroma::Yuv420,
                bit_depth: 8,
                max: Size::new(4096, 2304),
            }],
            probed_with: "Fake GPU 9000 32.0.15.1".to_owned(),
        }
    }

    #[test]
    fn the_cache_returns_what_was_stored_for_the_same_adapter_and_driver() {
        assert_eq!(
            from_cache(&to_cache(&sample()), "Fake GPU 9000 32.0.15.1"),
            Some(sample())
        );
    }

    #[test]
    fn a_cached_format_whose_parameter_sets_cannot_be_written_is_never_advertised() {
        let mut stored = sample();
        stored.encode.extend(
            [(Chroma::Yuv420, 10), (Chroma::Yuv422, 8)].map(|(chroma, bit_depth)| EncodeCap {
                codec: Codec::Hevc,
                chroma,
                bit_depth,
                max: Size::new(3840, 2160),
                max_fps: 60,
                ltr: false,
            }),
        );
        assert_eq!(
            from_cache(&to_cache(&stored), "Fake GPU 9000 32.0.15.1"),
            Some(sample())
        );
    }

    #[test]
    fn the_cache_is_ignored_after_a_driver_update_or_when_unreadable() {
        assert_eq!(from_cache(&to_cache(&sample()), "Fake GPU 9000 32.0.15.2"), None);
        assert_eq!(from_cache("not json", "Fake GPU 9000 32.0.15.1"), None);
    }
}
