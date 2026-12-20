use openremote_media::{Chroma, Codec, Size};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Clip {
    pub(crate) codec: Codec,
    pub(crate) chroma: Chroma,
    pub(crate) bit_depth: u8,
    pub(crate) size: Size,
    pub(crate) rgb: [u8; 3],
    pub(crate) data: &'static [u8],
}

const SIDE: Size = Size::new(256, 256);

pub(crate) const CLIPS: [Clip; 4] = [
    Clip {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        size: SIDE,
        rgb: [0, 0, 255],
        data: include_bytes!("clips/hevc_444.hevc"),
    },
    Clip {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv422,
        bit_depth: 10,
        size: SIDE,
        rgb: [255, 255, 0],
        data: include_bytes!("clips/hevc_422_10.hevc"),
    },
    Clip {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv420,
        bit_depth: 8,
        size: SIDE,
        rgb: [0, 255, 0],
        data: include_bytes!("clips/hevc_420.hevc"),
    },
    Clip {
        codec: Codec::H264,
        chroma: Chroma::Yuv420,
        bit_depth: 8,
        size: SIDE,
        rgb: [255, 0, 0],
        data: include_bytes!("clips/h264_420.h264"),
    },
];
