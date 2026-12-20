use openremote_media::{Chroma, Codec, EncodeCap, Size, bitstream::SpsFormat};
use openremote_store::{Document, Format};
use serde::{Deserialize, Serialize};

pub(crate) const FILE_NAME: &str = "codec-caps.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CapsCache {
    probed_with: String,
    encode: Vec<CachedCap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct CachedCap {
    hevc: bool,
    chroma: u8,
    bit_depth: u8,
    max_w: u32,
    max_h: u32,
    max_fps: u32,
    ltr: bool,
}

impl Document for CapsCache {
    const FORMAT: Format = Format::Json;
}

impl CapsCache {
    pub(crate) fn new(probed_with: &str, caps: &[EncodeCap]) -> Self {
        Self {
            probed_with: probed_with.to_owned(),
            encode: caps.iter().map(CachedCap::from).collect(),
        }
    }

    pub(crate) fn caps_for(&self, probed_with: &str) -> Option<Vec<EncodeCap>> {
        (!probed_with.is_empty() && self.probed_with == probed_with)
            .then(|| self.encode.iter().filter_map(|cap| cap.restore()).collect())
    }
}

impl From<&EncodeCap> for CachedCap {
    fn from(cap: &EncodeCap) -> Self {
        Self {
            hevc: cap.codec == Codec::Hevc,
            chroma: match cap.chroma {
                Chroma::Yuv420 => 0,
                Chroma::Yuv422 => 1,
                Chroma::Yuv444 => 2,
            },
            bit_depth: cap.bit_depth,
            max_w: cap.max.w,
            max_h: cap.max.h,
            max_fps: cap.max_fps,
            ltr: cap.ltr,
        }
    }
}

impl CachedCap {
    fn restore(self) -> Option<EncodeCap> {
        let cap = EncodeCap {
            codec: if self.hevc { Codec::Hevc } else { Codec::H264 },
            chroma: match self.chroma {
                0 => Chroma::Yuv420,
                1 => Chroma::Yuv422,
                2 => Chroma::Yuv444,
                _ => return None,
            },
            bit_depth: self.bit_depth,
            max: Size::new(self.max_w, self.max_h),
            max_fps: self.max_fps,
            ltr: self.ltr,
        };
        SpsFormat {
            chroma: cap.chroma,
            bit_depth: cap.bit_depth,
        }
        .writable()
        .then_some(cap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps() -> Vec<EncodeCap> {
        vec![
            EncodeCap {
                codec: Codec::Hevc,
                chroma: Chroma::Yuv444,
                bit_depth: 8,
                max: Size::new(4096, 2304),
                max_fps: 60,
                ltr: false,
            },
            EncodeCap {
                codec: Codec::H264,
                chroma: Chroma::Yuv420,
                bit_depth: 8,
                max: Size::new(4096, 2304),
                max_fps: 60,
                ltr: true,
            },
        ]
    }

    #[test]
    fn cached_caps_are_reused_for_the_same_gpu_and_driver() {
        let cache = CapsCache::new("vaapi Intel iHD 24.1.0 renderD128", &caps());
        assert_eq!(cache.caps_for("vaapi Intel iHD 24.1.0 renderD128"), Some(caps()));
    }

    #[test]
    fn a_new_driver_or_an_unknown_key_forces_a_new_probe() {
        let cache = CapsCache::new("vaapi Intel iHD 24.1.0 renderD128", &caps());
        assert_eq!(cache.caps_for("vaapi Intel iHD 24.2.0 renderD128"), None);
        assert_eq!(CapsCache::default().caps_for(""), None);
    }

    #[test]
    fn a_cached_format_whose_parameter_sets_cannot_be_written_is_never_advertised() {
        let unwritable =
            [(Chroma::Yuv420, 10), (Chroma::Yuv422, 8), (Chroma::Yuv444, 10)].map(|(chroma, bit_depth)| {
                EncodeCap {
                    codec: Codec::Hevc,
                    chroma,
                    bit_depth,
                    max: Size::new(3840, 2160),
                    max_fps: 60,
                    ltr: false,
                }
            });
        let mut stored = caps();
        stored.extend(unwritable);
        let cache = CapsCache::new("nvenc 580.95", &stored);
        assert_eq!(cache.caps_for("nvenc 580.95"), Some(caps()));
    }

    #[test]
    fn the_cache_survives_a_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let cache = CapsCache::new("nvenc 580.95", &caps());
        openremote_store::save(&path, &cache).unwrap();
        let loaded: CapsCache = openremote_store::load(&path).unwrap();
        assert_eq!(loaded.caps_for("nvenc 580.95"), Some(caps()));
    }
}
