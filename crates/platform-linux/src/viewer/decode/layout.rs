use ffmpeg_sys_next::AVPixelFormat;
use openremote_media::{Chroma, Size};
use vulkanalia::vk;

use crate::viewer::planes;

const R8: u32 = u32::from_le_bytes(*b"R8  ");
const GR88: u32 = u32::from_le_bytes(*b"GR88");
const R16: u32 = u32::from_le_bytes(*b"R16 ");
const GR1616: u32 = u32::from_le_bytes(*b"GR32");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlanePlan {
    pub(crate) chroma: Chroma,
    pub(crate) wide: bool,
}

impl PlanePlan {
    pub(crate) fn from_surface(format: AVPixelFormat) -> Option<Self> {
        let (chroma, wide) = match format {
            AVPixelFormat::AV_PIX_FMT_NV12 => (Chroma::Yuv420, false),
            AVPixelFormat::AV_PIX_FMT_P010LE => (Chroma::Yuv420, true),
            AVPixelFormat::AV_PIX_FMT_NV16 => (Chroma::Yuv422, false),
            AVPixelFormat::AV_PIX_FMT_P210LE => (Chroma::Yuv422, true),
            AVPixelFormat::AV_PIX_FMT_NV24 => (Chroma::Yuv444, false),
            AVPixelFormat::AV_PIX_FMT_P410LE => (Chroma::Yuv444, true),
            _ => return None,
        };
        Some(Self { chroma, wide })
    }

    pub(crate) fn fits(self, video: Size, chroma: Size, bit_depth: u8) -> bool {
        self.wide == (planes::sample_bytes(bit_depth) == 2)
            && planes::chroma_size(video, self.chroma) == chroma
    }

    pub(crate) const fn formats(self) -> [vk::Format; 2] {
        if self.wide {
            [vk::Format::R16_UNORM, vk::Format::R16G16_UNORM]
        } else {
            [vk::Format::R8_UNORM, vk::Format::R8G8_UNORM]
        }
    }

    pub(crate) const fn layer_fourccs(self) -> [u32; 2] {
        if self.wide { [R16, GR1616] } else { [R8, GR88] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_plane_surfaces_map_to_their_subsampling_and_width() {
        assert_eq!(
            PlanePlan::from_surface(AVPixelFormat::AV_PIX_FMT_NV12),
            Some(PlanePlan {
                chroma: Chroma::Yuv420,
                wide: false
            })
        );
        assert_eq!(
            PlanePlan::from_surface(AVPixelFormat::AV_PIX_FMT_P210LE),
            Some(PlanePlan {
                chroma: Chroma::Yuv422,
                wide: true
            })
        );
        assert_eq!(
            PlanePlan::from_surface(AVPixelFormat::AV_PIX_FMT_NV24),
            Some(PlanePlan {
                chroma: Chroma::Yuv444,
                wide: false
            })
        );
    }

    #[test]
    fn packed_and_three_plane_surfaces_have_no_plan() {
        for format in [
            AVPixelFormat::AV_PIX_FMT_YUV444P,
            AVPixelFormat::AV_PIX_FMT_VUYX,
            AVPixelFormat::AV_PIX_FMT_Y210LE,
            AVPixelFormat::AV_PIX_FMT_XV30LE,
        ] {
            assert_eq!(PlanePlan::from_surface(format), None);
        }
    }

    #[test]
    fn a_plan_fits_only_the_stream_it_was_decoded_for() {
        let nv12 = PlanePlan {
            chroma: Chroma::Yuv420,
            wide: false,
        };
        let video = Size::new(1920, 1080);
        assert!(nv12.fits(video, Size::new(960, 540), 8));
        assert!(!nv12.fits(video, Size::new(960, 540), 10));
        assert!(!nv12.fits(video, video, 8));
    }

    #[test]
    fn ten_bit_planes_use_sixteen_bit_textures_like_software_pictures() {
        let p010 = PlanePlan {
            chroma: Chroma::Yuv420,
            wide: true,
        };
        assert_eq!(p010.formats(), [vk::Format::R16_UNORM, vk::Format::R16G16_UNORM]);
        assert_eq!(p010.layer_fourccs(), [0x2036_3152, 0x3233_5247]);
    }

    #[test]
    fn eight_bit_layers_are_r8_and_gr88() {
        let nv12 = PlanePlan {
            chroma: Chroma::Yuv420,
            wide: false,
        };
        assert_eq!(nv12.formats(), [vk::Format::R8_UNORM, vk::Format::R8G8_UNORM]);
        assert_eq!(nv12.layer_fourccs(), [0x2020_3852, 0x3838_5247]);
    }
}
