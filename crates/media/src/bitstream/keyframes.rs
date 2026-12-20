use crate::types::{Chroma, Codec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keyframe {
    pub codec: Codec,
    pub chroma: Chroma,
    pub bit_depth: u8,
    pub annexb: &'static [u8],
}

pub const RECORDED: [Keyframe; 4] = [
    Keyframe {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        annexb: include_bytes!("../../keyframes/hevc-444-8bit.h265"),
    },
    Keyframe {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv422,
        bit_depth: 10,
        annexb: include_bytes!("../../keyframes/hevc-422-10bit.h265"),
    },
    Keyframe {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv420,
        bit_depth: 8,
        annexb: include_bytes!("../../keyframes/hevc-420-8bit.h265"),
    },
    Keyframe {
        codec: Codec::H264,
        chroma: Chroma::Yuv420,
        bit_depth: 8,
        annexb: include_bytes!("../../keyframes/h264-420-8bit.h264"),
    },
];
