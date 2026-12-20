use openremote_media::{Chroma, Codec, Size};
use vulkanalia::vk;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VaProfile {
    pub(crate) profile: i32,
    pub(crate) render_target: u32,
}

const VA_H264_HIGH: i32 = 7;
const VA_HEVC_MAIN: i32 = 17;
const VA_HEVC_MAIN_422_10: i32 = 24;
const VA_HEVC_MAIN_444: i32 = 26;
const VA_YUV420: u32 = 0x1;
const VA_YUV444: u32 = 0x4;
const VA_YUV422_10: u32 = 0x200;

pub(crate) const fn va(codec: Codec, chroma: Chroma, bit_depth: u8) -> Option<VaProfile> {
    let (profile, render_target) = match (codec, chroma, bit_depth) {
        (Codec::H264, Chroma::Yuv420, 8) => (VA_H264_HIGH, VA_YUV420),
        (Codec::Hevc, Chroma::Yuv420, 8) => (VA_HEVC_MAIN, VA_YUV420),
        (Codec::Hevc, Chroma::Yuv422, 10) => (VA_HEVC_MAIN_422_10, VA_YUV422_10),
        (Codec::Hevc, Chroma::Yuv444, 8) => (VA_HEVC_MAIN_444, VA_YUV444),
        _ => return None,
    };
    Some(VaProfile {
        profile,
        render_target,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VulkanProfile {
    pub(crate) operation: vk::VideoCodecOperationFlagsKHR,
    pub(crate) subsampling: vk::VideoChromaSubsamplingFlagsKHR,
    pub(crate) depth: vk::VideoComponentBitDepthFlagsKHR,
    pub(crate) idc: i32,
}

const H264_HIGH: i32 = 100;
const HEVC_MAIN: i32 = 1;
const HEVC_RANGE_EXTENSIONS: i32 = 4;

pub(crate) fn vulkan(codec: Codec, chroma: Chroma, bit_depth: u8) -> Option<VulkanProfile> {
    let (operation, idc) = match (codec, chroma, bit_depth) {
        (Codec::H264, Chroma::Yuv420, 8) => (vk::VideoCodecOperationFlagsKHR::DECODE_H264, H264_HIGH),
        (Codec::Hevc, Chroma::Yuv420, 8) => (vk::VideoCodecOperationFlagsKHR::DECODE_H265, HEVC_MAIN),
        (Codec::Hevc, Chroma::Yuv422 | Chroma::Yuv444, _) => (
            vk::VideoCodecOperationFlagsKHR::DECODE_H265,
            HEVC_RANGE_EXTENSIONS,
        ),
        _ => return None,
    };
    let subsampling = match chroma {
        Chroma::Yuv420 => vk::VideoChromaSubsamplingFlagsKHR::_420,
        Chroma::Yuv422 => vk::VideoChromaSubsamplingFlagsKHR::_422,
        Chroma::Yuv444 => vk::VideoChromaSubsamplingFlagsKHR::_444,
    };
    let depth = match bit_depth {
        8 => vk::VideoComponentBitDepthFlagsKHR::_8,
        10 => vk::VideoComponentBitDepthFlagsKHR::_10,
        _ => return None,
    };
    Some(VulkanProfile {
        operation,
        subsampling,
        depth,
        idc,
    })
}

pub(crate) fn limit(min: Size, max: Size, probe: Size) -> Option<Size> {
    (min.fits_within(probe) && probe.fits_within(max)).then_some(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hevc_444_asks_vaapi_for_main_444_with_a_444_render_target() {
        assert_eq!(
            va(Codec::Hevc, Chroma::Yuv444, 8),
            Some(VaProfile {
                profile: 26,
                render_target: 4
            })
        );
    }

    #[test]
    fn every_negotiable_format_has_a_vaapi_profile() {
        assert_eq!(
            va(Codec::Hevc, Chroma::Yuv422, 10).map(|found| found.profile),
            Some(24)
        );
        assert_eq!(
            va(Codec::Hevc, Chroma::Yuv420, 8).map(|found| found.profile),
            Some(17)
        );
        assert_eq!(
            va(Codec::H264, Chroma::Yuv420, 8).map(|found| found.profile),
            Some(7)
        );
        assert_eq!(va(Codec::H264, Chroma::Yuv444, 8), None);
    }

    #[test]
    fn hevc_range_extension_formats_use_the_rext_profile_in_vulkan() {
        let found = vulkan(Codec::Hevc, Chroma::Yuv444, 8).unwrap();
        assert_eq!(found.idc, 4);
        assert_eq!(found.subsampling, vk::VideoChromaSubsamplingFlagsKHR::_444);
        assert_eq!(found.depth, vk::VideoComponentBitDepthFlagsKHR::_8);
        let found = vulkan(Codec::Hevc, Chroma::Yuv422, 10).unwrap();
        assert_eq!(
            (found.idc, found.depth),
            (4, vk::VideoComponentBitDepthFlagsKHR::_10)
        );
    }

    #[test]
    fn plain_hevc_and_h264_use_main_and_high() {
        let hevc = vulkan(Codec::Hevc, Chroma::Yuv420, 8).unwrap();
        assert_eq!(
            (hevc.operation, hevc.idc),
            (vk::VideoCodecOperationFlagsKHR::DECODE_H265, 1)
        );
        let h264 = vulkan(Codec::H264, Chroma::Yuv420, 8).unwrap();
        assert_eq!(
            (h264.operation, h264.idc),
            (vk::VideoCodecOperationFlagsKHR::DECODE_H264, 100)
        );
        assert_eq!(vulkan(Codec::H264, Chroma::Yuv422, 10), None);
    }

    #[test]
    fn a_hardware_limit_counts_only_when_the_probe_clip_is_inside_it() {
        let probe = Size::new(256, 256);
        let max = Size::new(4096, 2304);
        assert_eq!(limit(Size::new(64, 64), max, probe), Some(max));
        assert_eq!(limit(Size::new(272, 272), max, probe), None);
        assert_eq!(limit(Size::new(16, 16), Size::new(128, 128), probe), None);
    }
}
