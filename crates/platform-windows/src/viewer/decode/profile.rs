use openremote_media::{Chroma, Codec, Size};

pub(crate) const PROBE_SIZES: [Size; 5] = [
    Size::new(7680, 4320),
    Size::new(5120, 2880),
    Size::new(3840, 2160),
    Size::new(2560, 1440),
    Size::new(1920, 1080),
];

const HEVC_ALIGNMENT: u32 = 128;
const H264_ALIGNMENT: u32 = 16;
const TALL_ALIGNMENT: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Profile {
    HevcMain,
    HevcMain444,
    H264,
}

impl Profile {
    pub(crate) const ALL: [Self; 3] = [Self::HevcMain, Self::HevcMain444, Self::H264];

    pub(crate) fn for_stream(codec: Codec, chroma: Chroma, bit_depth: u8) -> Option<Self> {
        match (codec, chroma, bit_depth) {
            (Codec::Hevc, Chroma::Yuv420, 8) => Some(Self::HevcMain),
            (Codec::Hevc, Chroma::Yuv444, 8) => Some(Self::HevcMain444),
            (Codec::H264, Chroma::Yuv420, 8) => Some(Self::H264),
            _ => None,
        }
    }

    pub(crate) fn codec(self) -> Codec {
        match self {
            Self::HevcMain | Self::HevcMain444 => Codec::Hevc,
            Self::H264 => Codec::H264,
        }
    }

    pub(crate) fn chroma(self) -> Chroma {
        match self {
            Self::HevcMain444 => Chroma::Yuv444,
            Self::HevcMain | Self::H264 => Chroma::Yuv420,
        }
    }

    pub(crate) fn texture_size(self, coded: Size, height_multiple_of_32: bool) -> Size {
        let alignment = match self.codec() {
            Codec::Hevc => HEVC_ALIGNMENT,
            Codec::H264 => H264_ALIGNMENT,
        };
        let vertical = if height_multiple_of_32 {
            alignment.max(TALL_ALIGNMENT)
        } else {
            alignment
        };
        Size::new(
            coded.w.next_multiple_of(alignment),
            coded.h.next_multiple_of(vertical),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_8_bit_hevc_420_and_444_and_h264_420_have_a_profile() {
        let cases = [
            (Codec::Hevc, Chroma::Yuv420, 8, Some(Profile::HevcMain)),
            (Codec::Hevc, Chroma::Yuv444, 8, Some(Profile::HevcMain444)),
            (Codec::H264, Chroma::Yuv420, 8, Some(Profile::H264)),
            (Codec::Hevc, Chroma::Yuv422, 8, None),
            (Codec::Hevc, Chroma::Yuv420, 10, None),
            (Codec::H264, Chroma::Yuv444, 8, None),
        ];
        for (codec, chroma, depth, expected) in cases {
            let profile = Profile::for_stream(codec, chroma, depth);
            assert_eq!(profile, expected, "{codec:?} {chroma:?} {depth}");
            if let Some(profile) = profile {
                assert_eq!((profile.codec(), profile.chroma()), (codec, chroma));
            }
        }
        assert_eq!(Profile::ALL.len(), 3);
    }

    #[test]
    fn textures_are_aligned_for_the_codec_and_the_driver() {
        let cases = [
            (
                Profile::HevcMain,
                Size::new(1920, 1080),
                false,
                Size::new(1920, 1152),
            ),
            (
                Profile::HevcMain444,
                Size::new(1366, 768),
                false,
                Size::new(1408, 768),
            ),
            (Profile::H264, Size::new(1920, 1080), false, Size::new(1920, 1088)),
            (Profile::H264, Size::new(1920, 1080), true, Size::new(1920, 1088)),
            (Profile::H264, Size::new(1280, 720), true, Size::new(1280, 736)),
        ];
        for (profile, coded, tall, expected) in cases {
            assert_eq!(
                profile.texture_size(coded, tall),
                expected,
                "{profile:?} {coded:?} {tall}"
            );
        }
    }

    #[test]
    fn probe_sizes_run_from_largest_to_smallest() {
        assert!(
            PROBE_SIZES
                .windows(2)
                .all(|pair| pair[0].w * pair[0].h > pair[1].w * pair[1].h)
        );
    }
}
