use openremote_media::{
    ColorSpace, Size,
    bitstream::{h264_parameter_sets, hevc_parameter_sets},
};
use windows::Win32::Media::MediaFoundation::{
    D3D12_VIDEO_ENCODER_DESC, D3D12_VIDEO_ENCODER_FLAG_NONE, D3D12_VIDEO_ENCODER_HEAP_DESC,
    D3D12_VIDEO_ENCODER_HEAP_FLAG_NONE, D3D12_VIDEO_ENCODER_MOTION_ESTIMATION_PRECISION_MODE_MAXIMUM,
    D3D12_VIDEO_ENCODER_SUPPORT_FLAG_RATE_CONTROL_RECONFIGURATION_AVAILABLE,
    D3D12_VIDEO_ENCODER_SUPPORT_FLAG_RATE_CONTROL_VBV_SIZE_CONFIG_AVAILABLE,
    D3D12_VIDEO_ENCODER_SUPPORT_FLAG_READABLE_RECONSTRUCTED_PICTURE_LAYOUT_AVAILABLE,
    D3D12_VIDEO_ENCODER_SUPPORT_FLAG_RECONSTRUCTED_FRAMES_REQUIRE_TEXTURE_ARRAYS,
    D3D12_VIDEO_ENCODER_SUPPORT_FLAGS, D3D12_VIDEO_ENCODER_TIER_HEVC_HIGH, ID3D12VideoDevice3,
    ID3D12VideoEncoder, ID3D12VideoEncoderHeap,
};

use super::{
    caps::{self, Capabilities, Support, Tools},
    headers::{h264_coding, hevc_coded_size, hevc_coding, level_idc, sequence},
    picture::Layout,
    rate::RateTargets,
    references::Dpb,
    settings::{Rate, Settings, resolution},
};
use crate::error::{OsContext, WindowsError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Geometry {
    pub(crate) picture: Size,
    pub(crate) target: Size,
}

#[derive(Debug)]
pub(crate) struct Session {
    pub(crate) encoder: ID3D12VideoEncoder,
    pub(crate) heap: ID3D12VideoEncoderHeap,
    pub(crate) settings: Settings,
    pub(crate) rate: Rate,
    pub(crate) headers: Vec<u8>,
    flags: D3D12_VIDEO_ENCODER_SUPPORT_FLAGS,
}

impl Session {
    pub(crate) fn open(
        video: &ID3D12VideoDevice3,
        capabilities: &Capabilities,
        geometry: Geometry,
        color: ColorSpace,
        targets: RateTargets,
    ) -> Result<Self, WindowsError> {
        let (support, rate) = negotiate(video, capabilities, geometry.target, targets)?;
        Ok(Self {
            encoder: encoder(video, &support.settings)?,
            heap: heap(video, &support.settings, geometry.target)?,
            headers: parameter_sets(capabilities, &support, geometry, color)?,
            settings: support.settings,
            rate,
            flags: support.flags,
        })
    }

    pub(crate) const fn reconfigurable(&self) -> bool {
        self.flags
            .contains(D3D12_VIDEO_ENCODER_SUPPORT_FLAG_RATE_CONTROL_RECONFIGURATION_AVAILABLE)
    }

    pub(crate) const fn picture_layout(&self) -> Layout {
        Layout {
            array: self
                .flags
                .contains(D3D12_VIDEO_ENCODER_SUPPORT_FLAG_RECONSTRUCTED_FRAMES_REQUIRE_TEXTURE_ARRAYS),
            reference_only: !self
                .flags
                .contains(D3D12_VIDEO_ENCODER_SUPPORT_FLAG_READABLE_RECONSTRUCTED_PICTURE_LAYOUT_AVAILABLE),
        }
    }
}

fn negotiate(
    video: &ID3D12VideoDevice3,
    capabilities: &Capabilities,
    target: Size,
    targets: RateTargets,
) -> Result<(Support, Rate), WindowsError> {
    let sized = Rate::new(capabilities.rate_mode, true, targets);
    if let Some(support) = caps::support(video, capabilities, target, &sized)
        && support
            .flags
            .contains(D3D12_VIDEO_ENCODER_SUPPORT_FLAG_RATE_CONTROL_VBV_SIZE_CONFIG_AVAILABLE)
    {
        return Ok((support, sized));
    }
    let plain = Rate::new(capabilities.rate_mode, false, targets);
    let support = caps::support(video, capabilities, target, &plain).ok_or(WindowsError::Unsupported(
        "this D3D12 video encoder configuration",
    ))?;
    tracing::warn!(
        "the D3D12 video encoder takes no VBV size, so a single frame may exceed one frame of bits"
    );
    Ok((support, plain))
}

fn parameter_sets(
    capabilities: &Capabilities,
    support: &Support,
    geometry: Geometry,
    color: ColorSpace,
) -> Result<Vec<u8>, WindowsError> {
    let profile = capabilities.settings.profile;
    let level_idc = level_idc(profile.codec(), support.settings.level_index()).ok_or(
        WindowsError::Unsupported("the encoder level the driver suggested"),
    )?;
    let references = u8::try_from(Dpb::references(capabilities.long_term)).unwrap_or(u8::MAX);
    let sequence = sequence(geometry.picture, profile.chroma(), level_idc, references, color);
    Ok(match capabilities.tools {
        Tools::H264(tools) => h264_parameter_sets(&sequence, &h264_coding(geometry.target, tools)),
        Tools::Hevc { layout, tools } => hevc_parameter_sets(
            &sequence,
            &hevc_coding(
                hevc_coded_size(geometry.target, layout, support.block),
                support.settings.hevc_level.Tier == D3D12_VIDEO_ENCODER_TIER_HEVC_HIGH,
                layout,
                tools,
            ),
        ),
    })
}

fn encoder(video: &ID3D12VideoDevice3, settings: &Settings) -> Result<ID3D12VideoEncoder, WindowsError> {
    let desc = D3D12_VIDEO_ENCODER_DESC {
        NodeMask: 0,
        Flags: D3D12_VIDEO_ENCODER_FLAG_NONE,
        EncodeCodec: settings.codec(),
        EncodeProfile: settings.profile_desc(),
        InputFormat: settings.format(),
        CodecConfiguration: settings.configuration(),
        MaxMotionEstimationPrecision: D3D12_VIDEO_ENCODER_MOTION_ESTIMATION_PRECISION_MODE_MAXIMUM,
    };
    unsafe { video.CreateVideoEncoder(&raw const desc) }.os("ID3D12VideoDevice3::CreateVideoEncoder")
}

fn heap(
    video: &ID3D12VideoDevice3,
    settings: &Settings,
    target: Size,
) -> Result<ID3D12VideoEncoderHeap, WindowsError> {
    let resolutions = [resolution(target)];
    let desc = D3D12_VIDEO_ENCODER_HEAP_DESC {
        NodeMask: 0,
        Flags: D3D12_VIDEO_ENCODER_HEAP_FLAG_NONE,
        EncodeCodec: settings.codec(),
        EncodeProfile: settings.profile_desc(),
        EncodeLevel: settings.level(),
        ResolutionsListCount: 1,
        pResolutionList: resolutions.as_ptr(),
    };
    unsafe { video.CreateVideoEncoderHeap(&raw const desc) }.os("ID3D12VideoDevice3::CreateVideoEncoderHeap")
}
