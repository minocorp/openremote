use openremote_media::{Chroma, Codec, ColorSpace};

use super::sys;
use crate::frame::{ABGR8888, ARGB8888, Pixels, XBGR8888, XRGB8888};

pub(super) const INFINITE_GOP: u32 = 0xffff_ffff;
pub(super) const FORCE_IDR: u32 = 0x2;
pub(super) const OUTPUT_PARAMETER_SETS: u32 = 0x4;
const SESSION_EXTENDED: u32 = 1 << 31;
const STRUCT_MARKER: u32 = 0x7 << 28;
const API_MAJOR: u32 = sys::NVENCAPI_MAJOR_VERSION;
const API_MINOR: u32 = sys::NVENCAPI_MINOR_VERSION;
const BT709: u32 = 1;
const DISPLAY_P3_PRIMARIES: u32 = 12;
const SRGB_TRANSFER: u32 = 13;
const UNSPECIFIED_VIDEO_FORMAT: u32 = 5;

pub(super) const API_VERSION: u32 = API_MAJOR | (API_MINOR << 24);

pub(super) const fn struct_version(number: u32) -> u32 {
    API_VERSION | (number << 16) | STRUCT_MARKER
}

pub(super) const fn extended_struct_version(number: u32) -> u32 {
    struct_version(number) | SESSION_EXTENDED
}

pub(super) const FUNCTION_LIST_VERSION: u32 = struct_version(2);
pub(super) const OPEN_SESSION_VERSION: u32 = struct_version(1);
pub(super) const CONFIG_VERSION: u32 = extended_struct_version(8);
pub(super) const INITIALIZE_VERSION: u32 = extended_struct_version(6);
pub(super) const RECONFIGURE_VERSION: u32 = extended_struct_version(1);
pub(super) const PRESET_CONFIG_VERSION: u32 = extended_struct_version(4);
pub(super) const PIC_PARAMS_VERSION: u32 = extended_struct_version(6);
pub(super) const LOCK_BITSTREAM_VERSION: u32 = extended_struct_version(1);
pub(super) const MAP_INPUT_VERSION: u32 = struct_version(4);
pub(super) const REGISTER_RESOURCE_VERSION: u32 = struct_version(4);
pub(super) const CREATE_BITSTREAM_VERSION: u32 = struct_version(1);
pub(super) const SEQUENCE_PARAMS_VERSION: u32 = struct_version(1);

pub(super) const fn driver_supports_header(max_supported: u32) -> bool {
    max_supported >= (API_MAJOR << 4) | API_MINOR
}

pub(super) const fn buffer_format(fourcc: u32) -> Option<sys::NV_ENC_BUFFER_FORMAT> {
    match fourcc {
        XRGB8888 | ARGB8888 => Some(sys::_NV_ENC_BUFFER_FORMAT_NV_ENC_BUFFER_FORMAT_ARGB),
        XBGR8888 | ABGR8888 => Some(sys::_NV_ENC_BUFFER_FORMAT_NV_ENC_BUFFER_FORMAT_ABGR),
        _ => None,
    }
}

pub(super) fn input_format(pixels: &Pixels, scaled: bool) -> Option<sys::NV_ENC_BUFFER_FORMAT> {
    match pixels {
        Pixels::Dmabuf(dmabuf) if scaled => {
            buffer_format(dmabuf.fourcc).map(|_| sys::_NV_ENC_BUFFER_FORMAT_NV_ENC_BUFFER_FORMAT_ABGR)
        }
        Pixels::Dmabuf(dmabuf) => buffer_format(dmabuf.fourcc),
        Pixels::Memory(memory) => buffer_format(memory.fourcc),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Colour {
    pub(super) primaries: u32,
    pub(super) transfer: u32,
    pub(super) matrix: u32,
    pub(super) video_format: u32,
}

pub(super) const fn colour(color: ColorSpace) -> Colour {
    Colour {
        primaries: match color {
            ColorSpace::Srgb => BT709,
            ColorSpace::DisplayP3 => DISPLAY_P3_PRIMARIES,
        },
        transfer: SRGB_TRANSFER,
        matrix: BT709,
        video_format: UNSPECIFIED_VIDEO_FORMAT,
    }
}

const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> sys::GUID {
    sys::GUID {
        Data1: data1,
        Data2: data2,
        Data3: data3,
        Data4: data4,
    }
}

pub(super) const H264_CODEC: sys::GUID = guid(
    0x6bc8_2762,
    0x4e63,
    0x4ca4,
    [0xaa, 0x85, 0x1e, 0x50, 0xf3, 0x21, 0xf6, 0xbf],
);
pub(super) const HEVC_CODEC: sys::GUID = guid(
    0x790c_dc88,
    0x4522,
    0x4d7b,
    [0x94, 0x25, 0xbd, 0xa9, 0x97, 0x5f, 0x76, 0x03],
);
const H264_HIGH: sys::GUID = guid(
    0xe7cb_c309,
    0x4f7a,
    0x4b89,
    [0xaf, 0x2a, 0xd5, 0x37, 0xc9, 0x2b, 0xe3, 0x10],
);
const HEVC_MAIN: sys::GUID = guid(
    0xb514_c39a,
    0xb55b,
    0x40fa,
    [0x87, 0x8f, 0xf1, 0x25, 0x3b, 0x4d, 0xfd, 0xec],
);
const HEVC_FREXT: sys::GUID = guid(
    0x51ec_32b5,
    0x1b4c,
    0x453c,
    [0x9c, 0xbd, 0xb6, 0x16, 0xbd, 0x62, 0x13, 0x41],
);
pub(super) const PRESET_P4: sys::GUID = guid(
    0x90a7_b826,
    0xdf06,
    0x4862,
    [0xb9, 0xd2, 0xcd, 0x6d, 0x73, 0xa0, 0x86, 0x81],
);

pub(super) const fn codec_guid(codec: Codec) -> sys::GUID {
    match codec {
        Codec::H264 => H264_CODEC,
        Codec::Hevc => HEVC_CODEC,
    }
}

pub(super) const fn profile_guid(codec: Codec, chroma: Chroma) -> sys::GUID {
    match (codec, chroma) {
        (Codec::H264, _) => H264_HIGH,
        (Codec::Hevc, Chroma::Yuv444) => HEVC_FREXT,
        (Codec::Hevc, _) => HEVC_MAIN,
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::Size;

    use super::*;
    use crate::frame::{Dmabuf, LINEAR_MODIFIER, Memory};

    #[test]
    fn struct_versions_follow_the_sdk_macro_for_api_12_1() {
        assert_eq!(API_VERSION, 0x0100_000c);
        assert_eq!(FUNCTION_LIST_VERSION, 0x7102_000c);
        assert_eq!(CONFIG_VERSION, 0xf108_000c);
        assert_eq!(INITIALIZE_VERSION, 0xf106_000c);
        assert_eq!(PIC_PARAMS_VERSION, 0xf106_000c);
        assert_eq!(REGISTER_RESOURCE_VERSION, 0x7104_000c);
    }

    #[test]
    fn a_driver_older_than_the_header_is_refused() {
        assert!(driver_supports_header(0xc1));
        assert!(driver_supports_header(0xd0));
        assert!(!driver_supports_header(0xc0));
        assert!(!driver_supports_header(0));
    }

    #[test]
    fn the_four_capture_formats_map_to_the_two_word_ordered_rgb_inputs() {
        let argb = Some(sys::_NV_ENC_BUFFER_FORMAT_NV_ENC_BUFFER_FORMAT_ARGB);
        let abgr = Some(sys::_NV_ENC_BUFFER_FORMAT_NV_ENC_BUFFER_FORMAT_ABGR);
        assert_eq!(buffer_format(XRGB8888), argb);
        assert_eq!(buffer_format(ARGB8888), argb);
        assert_eq!(buffer_format(XBGR8888), abgr);
        assert_eq!(buffer_format(ABGR8888), abgr);
        assert_eq!(buffer_format(0x3231_564e), None);
    }

    fn dmabuf(fourcc: u32) -> Pixels {
        Pixels::Dmabuf(Dmabuf {
            size: Size::new(1920, 1080),
            fourcc,
            modifier: LINEAR_MODIFIER,
            planes: Vec::new(),
        })
    }

    fn memory(fourcc: u32) -> Pixels {
        Pixels::Memory(Memory {
            size: Size::new(2, 1),
            fourcc,
            stride: 8,
            data: vec![0; 8],
        })
    }

    #[test]
    fn a_scaled_dmabuf_reaches_the_encoder_in_the_byte_order_of_the_scaler_target() {
        let argb = Some(sys::_NV_ENC_BUFFER_FORMAT_NV_ENC_BUFFER_FORMAT_ARGB);
        let abgr = Some(sys::_NV_ENC_BUFFER_FORMAT_NV_ENC_BUFFER_FORMAT_ABGR);
        let cases = [
            (dmabuf(XRGB8888), false, argb),
            (dmabuf(XRGB8888), true, abgr),
            (dmabuf(ARGB8888), true, abgr),
            (dmabuf(XBGR8888), true, abgr),
            (dmabuf(0x3231_564e), true, None),
            (memory(XRGB8888), false, argb),
            (memory(XRGB8888), true, argb),
            (memory(ABGR8888), true, abgr),
            (memory(0x3231_564e), true, None),
        ];
        for (pixels, scaled, expected) in cases {
            assert_eq!(input_format(&pixels, scaled), expected, "{pixels:?} {scaled}");
        }
    }

    #[test]
    fn the_stream_colour_matches_what_the_parameter_set_writer_says() {
        let srgb = colour(ColorSpace::Srgb);
        assert_eq!(
            (srgb.primaries, srgb.transfer, srgb.matrix, srgb.video_format),
            (1, 13, 1, 5)
        );
        assert_eq!(colour(ColorSpace::DisplayP3).primaries, 12);
    }

    #[test]
    fn profiles_follow_codec_and_chroma() {
        assert_eq!(profile_guid(Codec::Hevc, Chroma::Yuv444), HEVC_FREXT);
        assert_eq!(profile_guid(Codec::Hevc, Chroma::Yuv420), HEVC_MAIN);
        assert_eq!(profile_guid(Codec::H264, Chroma::Yuv420), H264_HIGH);
        assert_ne!(codec_guid(Codec::H264), codec_guid(Codec::Hevc));
    }
}
