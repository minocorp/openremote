use openremote_media::{Chroma, Codec};

use super::sys;
use crate::{
    frame::{ABGR8888, ARGB8888, XBGR8888, XRGB8888},
    headers::HevcTools,
};

const FEATURE_NOT_SUPPORTED: u32 = 0;
const FEATURE_REQUIRED: u32 = 2;
const FEATURE_MASK: u32 = 0b11;
const DEFAULT_LOG2_CTB: u32 = 5;
const DEFAULT_MAX_TRANSFORM_DEPTH: u32 = 2;
const MAX_LOG2_TRANSFORM: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Upload {
    pub(super) va_fourcc: u32,
    pub(super) opaque: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct YuvFormat {
    pub(super) rt_format: u32,
    pub(super) fourcc: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Feature {
    Amp = 2,
    Sao = 3,
    TransformSkip = 10,
    CuQpDelta = 11,
}

const XRGB_UPLOADS: [Upload; 2] = [
    Upload {
        va_fourcc: sys::VA_FOURCC_BGRX,
        opaque: false,
    },
    Upload {
        va_fourcc: sys::VA_FOURCC_BGRA,
        opaque: true,
    },
];
const ARGB_UPLOADS: [Upload; 1] = [Upload {
    va_fourcc: sys::VA_FOURCC_BGRA,
    opaque: false,
}];
const XBGR_UPLOADS: [Upload; 2] = [
    Upload {
        va_fourcc: sys::VA_FOURCC_RGBX,
        opaque: false,
    },
    Upload {
        va_fourcc: sys::VA_FOURCC_RGBA,
        opaque: true,
    },
];
const ABGR_UPLOADS: [Upload; 1] = [Upload {
    va_fourcc: sys::VA_FOURCC_RGBA,
    opaque: false,
}];

pub(super) const fn import_fourcc(drm_fourcc: u32) -> Option<u32> {
    match drm_fourcc {
        XRGB8888 => Some(sys::VA_FOURCC_BGRX),
        ARGB8888 => Some(sys::VA_FOURCC_BGRA),
        XBGR8888 => Some(sys::VA_FOURCC_RGBX),
        ABGR8888 => Some(sys::VA_FOURCC_RGBA),
        _ => None,
    }
}

pub(super) const fn upload_candidates(drm_fourcc: u32) -> &'static [Upload] {
    match drm_fourcc {
        XRGB8888 => &XRGB_UPLOADS,
        ARGB8888 => &ARGB_UPLOADS,
        XBGR8888 => &XBGR_UPLOADS,
        ABGR8888 => &ABGR_UPLOADS,
        _ => &[],
    }
}

pub(super) fn choose_upload(drm_fourcc: u32, available: &[u32]) -> Option<Upload> {
    upload_candidates(drm_fourcc)
        .iter()
        .find(|upload| available.contains(&upload.va_fourcc))
        .copied()
}

pub(super) const fn yuv_format(chroma: Chroma) -> Option<YuvFormat> {
    match chroma {
        Chroma::Yuv420 => Some(YuvFormat {
            rt_format: sys::VA_RT_FORMAT_YUV420,
            fourcc: sys::VA_FOURCC_NV12,
        }),
        Chroma::Yuv444 => Some(YuvFormat {
            rt_format: sys::VA_RT_FORMAT_YUV444,
            fourcc: sys::VA_FOURCC_AYUV,
        }),
        Chroma::Yuv422 => None,
    }
}

pub(super) const fn profile(codec: Codec, chroma: Chroma) -> Option<sys::VAProfile> {
    match (codec, chroma) {
        (Codec::H264, Chroma::Yuv420) => Some(sys::VAProfile_VAProfileH264High),
        (Codec::Hevc, Chroma::Yuv420) => Some(sys::VAProfile_VAProfileHEVCMain),
        (Codec::Hevc, Chroma::Yuv444) => Some(sys::VAProfile_VAProfileHEVCMain444),
        _ => None,
    }
}

pub(super) fn pick_entrypoint(available: &[sys::VAEntrypoint]) -> Option<sys::VAEntrypoint> {
    [
        sys::VAEntrypoint_VAEntrypointEncSliceLP,
        sys::VAEntrypoint_VAEntrypointEncSlice,
    ]
    .into_iter()
    .find(|entrypoint| available.contains(entrypoint))
}

pub(super) fn pick_rate_control(supported: u32) -> Option<u32> {
    [sys::VA_RC_VBR, sys::VA_RC_CBR]
        .into_iter()
        .find(|mode| supported & mode != 0)
}

pub(super) const fn supports_headers(packed_headers: u32) -> bool {
    let needed = sys::VA_ENC_PACKED_HEADER_SEQUENCE | sys::VA_ENC_PACKED_HEADER_PICTURE;
    packed_headers & needed == needed
}

pub(super) const fn supports_surface(rt_formats: u32, format: YuvFormat) -> bool {
    rt_formats & format.rt_format != 0
}

fn feature(features: u32, which: Feature) -> u32 {
    (features >> (2 * which as u32)) & FEATURE_MASK
}

fn field(value: u32, index: u32) -> u32 {
    (value >> (2 * index)) & FEATURE_MASK
}

pub(super) fn hevc_tools(features: Option<u32>, block_sizes: Option<u32>) -> HevcTools {
    let defaults = HevcTools::default();
    let decide = |which: Feature, default: bool| match features.map(|value| feature(value, which)) {
        Some(FEATURE_NOT_SUPPORTED) => false,
        Some(FEATURE_REQUIRED) => true,
        _ => default,
    };
    let mut tools = HevcTools {
        amp: decide(Feature::Amp, defaults.amp),
        sao: decide(Feature::Sao, defaults.sao),
        transform_skip: decide(Feature::TransformSkip, defaults.transform_skip),
        cu_qp_delta: decide(Feature::CuQpDelta, defaults.cu_qp_delta),
        ..defaults
    };
    if let Some(sizes) = block_sizes {
        let largest_tree = field(sizes, 0) + 3;
        let smallest_tree = field(sizes, 1) + 3;
        let smallest_coding = field(sizes, 2) + 3;
        let largest_transform = field(sizes, 3) + 2;
        let smallest_transform = field(sizes, 4) + 2;
        tools.log2_ctb = DEFAULT_LOG2_CTB.clamp(smallest_tree, largest_tree.max(smallest_tree));
        tools.log2_min_cb = smallest_coding.min(tools.log2_ctb);
        tools.log2_min_tb = smallest_transform.min(tools.log2_min_cb.saturating_sub(1)).max(2);
        tools.log2_max_tb = largest_transform
            .min(MAX_LOG2_TRANSFORM)
            .min(tools.log2_ctb)
            .max(tools.log2_min_tb);
        tools.max_transform_depth_inter = field(sizes, 5).min(DEFAULT_MAX_TRANSFORM_DEPTH);
        tools.max_transform_depth_intra = field(sizes, 7).min(DEFAULT_MAX_TRANSFORM_DEPTH);
    }
    tools
}

pub(super) fn split_parameter_sets(stream: &[u8]) -> (&[u8], &[u8]) {
    let last_start = stream
        .windows(4)
        .rposition(|window| window == [0, 0, 0, 1])
        .unwrap_or(0);
    stream.split_at(last_start)
}

#[cfg(test)]
mod tests {
    use openremote_media::{ColorSpace, Size, bitstream::SpsFormat};

    use super::*;
    use crate::headers::{Coding, parameter_sets};

    fn features(settings: &[(Feature, u32)]) -> u32 {
        settings.iter().fold(0, |value, (which, setting)| {
            value | (setting << (2 * *which as u32))
        })
    }

    #[test]
    fn the_four_capture_formats_map_to_the_va_fourccs_with_the_same_byte_order() {
        assert_eq!(import_fourcc(XRGB8888), Some(sys::VA_FOURCC_BGRX));
        assert_eq!(import_fourcc(ARGB8888), Some(sys::VA_FOURCC_BGRA));
        assert_eq!(import_fourcc(XBGR8888), Some(sys::VA_FOURCC_RGBX));
        assert_eq!(import_fourcc(ABGR8888), Some(sys::VA_FOURCC_RGBA));
        assert_eq!(import_fourcc(0x3231_564e), None);
    }

    #[test]
    fn an_x_format_is_uploaded_as_itself_or_as_an_opaque_alpha_format() {
        let both = [sys::VA_FOURCC_BGRX, sys::VA_FOURCC_BGRA];
        assert_eq!(
            choose_upload(XRGB8888, &both),
            Some(Upload {
                va_fourcc: sys::VA_FOURCC_BGRX,
                opaque: false
            })
        );
        assert_eq!(
            choose_upload(XRGB8888, &[sys::VA_FOURCC_BGRA]),
            Some(Upload {
                va_fourcc: sys::VA_FOURCC_BGRA,
                opaque: true
            })
        );
        assert_eq!(choose_upload(ARGB8888, &[sys::VA_FOURCC_BGRX]), None);
        assert_eq!(choose_upload(0, &both), None);
    }

    #[test]
    fn four_two_zero_uses_nv12_and_four_four_four_uses_ayuv() {
        assert_eq!(yuv_format(Chroma::Yuv420).unwrap().fourcc, sys::VA_FOURCC_NV12);
        assert_eq!(yuv_format(Chroma::Yuv444).unwrap().fourcc, sys::VA_FOURCC_AYUV);
        assert_eq!(yuv_format(Chroma::Yuv422), None);
    }

    #[test]
    fn profiles_exist_only_for_what_the_headers_can_describe() {
        assert_eq!(
            profile(Codec::Hevc, Chroma::Yuv444),
            Some(sys::VAProfile_VAProfileHEVCMain444)
        );
        assert_eq!(
            profile(Codec::Hevc, Chroma::Yuv420),
            Some(sys::VAProfile_VAProfileHEVCMain)
        );
        assert_eq!(
            profile(Codec::H264, Chroma::Yuv420),
            Some(sys::VAProfile_VAProfileH264High)
        );
        assert_eq!(profile(Codec::H264, Chroma::Yuv444), None);
    }

    #[test]
    fn the_low_power_entrypoint_is_preferred() {
        let both = [
            sys::VAEntrypoint_VAEntrypointEncSlice,
            sys::VAEntrypoint_VAEntrypointEncSliceLP,
        ];
        assert_eq!(
            pick_entrypoint(&both),
            Some(sys::VAEntrypoint_VAEntrypointEncSliceLP)
        );
        assert_eq!(
            pick_entrypoint(&both[..1]),
            Some(sys::VAEntrypoint_VAEntrypointEncSlice)
        );
        assert_eq!(pick_entrypoint(&[sys::VAEntrypoint_VAEntrypointVLD]), None);
    }

    #[test]
    fn variable_bitrate_is_preferred_over_constant() {
        assert_eq!(
            pick_rate_control(sys::VA_RC_CBR | sys::VA_RC_VBR | sys::VA_RC_CQP),
            Some(sys::VA_RC_VBR)
        );
        assert_eq!(pick_rate_control(sys::VA_RC_CBR), Some(sys::VA_RC_CBR));
        assert_eq!(pick_rate_control(sys::VA_RC_CQP), None);
    }

    #[test]
    fn our_own_headers_need_sequence_and_picture_packing() {
        assert!(supports_headers(
            sys::VA_ENC_PACKED_HEADER_SEQUENCE | sys::VA_ENC_PACKED_HEADER_PICTURE
        ));
        assert!(!supports_headers(sys::VA_ENC_PACKED_HEADER_SEQUENCE));
        assert!(!supports_headers(sys::VA_ENC_PACKED_HEADER_NONE));
    }

    #[test]
    fn surfaces_are_supported_when_the_driver_lists_the_format() {
        let format = yuv_format(Chroma::Yuv444).unwrap();
        assert!(supports_surface(
            sys::VA_RT_FORMAT_YUV420 | sys::VA_RT_FORMAT_YUV444,
            format
        ));
        assert!(!supports_surface(sys::VA_RT_FORMAT_YUV420, format));
    }

    #[test]
    fn without_driver_information_the_default_tools_are_used() {
        assert_eq!(hevc_tools(None, None), HevcTools::default());
    }

    #[test]
    fn required_features_are_switched_on_and_unsupported_ones_off() {
        let tools = hevc_tools(
            Some(features(&[
                (Feature::Amp, FEATURE_REQUIRED),
                (Feature::Sao, 1),
                (Feature::TransformSkip, FEATURE_NOT_SUPPORTED),
                (Feature::CuQpDelta, 1),
            ])),
            None,
        );
        assert!(tools.amp);
        assert!(!tools.sao);
        assert!(!tools.transform_skip);
        assert!(tools.cu_qp_delta);
    }

    #[test]
    fn block_sizes_are_clamped_to_what_the_driver_reports() {
        let sizes =
            |max_ctb: u32, min_ctb: u32, min_cb: u32, max_tb: u32, min_tb: u32, inter: u32, intra: u32| {
                max_ctb
                    | (min_ctb << 2)
                    | (min_cb << 4)
                    | (max_tb << 6)
                    | (min_tb << 8)
                    | (inter << 10)
                    | (intra << 14)
            };
        let wide = hevc_tools(None, Some(sizes(3, 1, 0, 3, 0, 3, 3)));
        assert_eq!(wide.log2_ctb, 5);
        assert_eq!(wide.log2_min_cb, 3);
        assert_eq!((wide.log2_min_tb, wide.log2_max_tb), (2, 5));
        assert_eq!(
            (wide.max_transform_depth_inter, wide.max_transform_depth_intra),
            (2, 2)
        );
        let only_64 = hevc_tools(None, Some(sizes(3, 3, 1, 3, 0, 1, 0)));
        assert_eq!(only_64.log2_ctb, 6);
        assert_eq!(only_64.log2_min_cb, 4);
        assert_eq!(
            (
                only_64.max_transform_depth_inter,
                only_64.max_transform_depth_intra
            ),
            (1, 0)
        );
        let only_16 = hevc_tools(None, Some(sizes(1, 1, 0, 2, 0, 2, 2)));
        assert_eq!(only_16.log2_ctb, 4);
        assert_eq!(only_16.log2_max_tb, 4);
    }

    #[test]
    fn the_picture_header_is_split_from_the_sequence_headers() {
        for (codec, sequence_units) in [(Codec::Hevc, 2), (Codec::H264, 1)] {
            let stream = parameter_sets(
                Coding {
                    codec,
                    chroma: Chroma::Yuv420,
                    size: Size::new(1280, 720),
                    fps: 60,
                    color: ColorSpace::Srgb,
                },
                HevcTools::default(),
            );
            let (sequence, picture) = split_parameter_sets(&stream);
            assert_eq!([sequence, picture].concat(), stream);
            assert_eq!(
                sequence
                    .windows(4)
                    .filter(|window| *window == [0, 0, 0, 1])
                    .count(),
                sequence_units
            );
            assert_eq!(
                picture
                    .windows(4)
                    .filter(|window| *window == [0, 0, 0, 1])
                    .count(),
                1
            );
            assert!(SpsFormat::find_in_annexb(codec, sequence).is_some());
            assert!(SpsFormat::find_in_annexb(codec, picture).is_none());
        }
    }
}
