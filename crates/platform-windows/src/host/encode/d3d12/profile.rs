use openremote_media::{Chroma, Codec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Profile {
    H264High,
    HevcMain,
    HevcMain444,
}

impl Profile {
    pub(crate) const fn for_format(codec: Codec, chroma: Chroma, bit_depth: u8) -> Option<Self> {
        match (codec, chroma, bit_depth) {
            (Codec::H264, Chroma::Yuv420, 8) => Some(Self::H264High),
            (Codec::Hevc, Chroma::Yuv420, 8) => Some(Self::HevcMain),
            (Codec::Hevc, Chroma::Yuv444, 8) => Some(Self::HevcMain444),
            _ => None,
        }
    }

    pub(crate) const fn codec(self) -> Codec {
        match self {
            Self::H264High => Codec::H264,
            Self::HevcMain | Self::HevcMain444 => Codec::Hevc,
        }
    }

    pub(crate) const fn chroma(self) -> Chroma {
        match self {
            Self::H264High | Self::HevcMain => Chroma::Yuv420,
            Self::HevcMain444 => Chroma::Yuv444,
        }
    }

    pub(crate) const fn long_term_references(self) -> bool {
        matches!(self, Self::HevcMain | Self::HevcMain444)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_eight_bit_high_main_and_main_four_four_four_are_offered() {
        let cases = [
            (Codec::H264, Chroma::Yuv420, 8, Some(Profile::H264High)),
            (Codec::Hevc, Chroma::Yuv420, 8, Some(Profile::HevcMain)),
            (Codec::Hevc, Chroma::Yuv444, 8, Some(Profile::HevcMain444)),
            (Codec::H264, Chroma::Yuv444, 8, None),
            (Codec::Hevc, Chroma::Yuv420, 10, None),
            (Codec::Hevc, Chroma::Yuv422, 8, None),
        ];
        for (codec, chroma, depth, expected) in cases {
            let profile = Profile::for_format(codec, chroma, depth);
            assert_eq!(profile, expected, "{codec:?} {chroma:?} {depth}");
            if let Some(profile) = profile {
                assert_eq!((profile.codec(), profile.chroma()), (codec, chroma));
            }
        }
    }

    #[test]
    fn long_term_references_are_offered_for_hevc_only() {
        assert!(Profile::HevcMain.long_term_references());
        assert!(Profile::HevcMain444.long_term_references());
        assert!(!Profile::H264High.long_term_references());
    }
}
