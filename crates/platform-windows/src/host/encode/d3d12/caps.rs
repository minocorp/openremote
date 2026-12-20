use std::{ffi::c_void, ptr};

use openremote_media::{
    Size,
    bitstream::{HevcLayout, HevcTools},
};
use windows::Win32::{
    Graphics::{
        Direct3D12::{
            D3D12_FEATURE_DATA_FORMAT_SUPPORT, D3D12_FEATURE_FORMAT_SUPPORT,
            D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW, ID3D12Device,
        },
        Dxgi::Common::DXGI_FORMAT,
    },
    Media::MediaFoundation::{
        D3D12_FEATURE_DATA_VIDEO_ENCODER_CODEC, D3D12_FEATURE_DATA_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT,
        D3D12_FEATURE_DATA_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT,
        D3D12_FEATURE_DATA_VIDEO_ENCODER_INPUT_FORMAT, D3D12_FEATURE_DATA_VIDEO_ENCODER_OUTPUT_RESOLUTION,
        D3D12_FEATURE_DATA_VIDEO_ENCODER_OUTPUT_RESOLUTION_RATIOS_COUNT,
        D3D12_FEATURE_DATA_VIDEO_ENCODER_PROFILE_LEVEL, D3D12_FEATURE_DATA_VIDEO_ENCODER_RATE_CONTROL_MODE,
        D3D12_FEATURE_DATA_VIDEO_ENCODER_RESOLUTION_SUPPORT_LIMITS,
        D3D12_FEATURE_DATA_VIDEO_ENCODER_RESOURCE_REQUIREMENTS, D3D12_FEATURE_DATA_VIDEO_ENCODER_SUPPORT,
        D3D12_FEATURE_VIDEO, D3D12_FEATURE_VIDEO_ENCODER_CODEC,
        D3D12_FEATURE_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT,
        D3D12_FEATURE_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT, D3D12_FEATURE_VIDEO_ENCODER_INPUT_FORMAT,
        D3D12_FEATURE_VIDEO_ENCODER_OUTPUT_RESOLUTION,
        D3D12_FEATURE_VIDEO_ENCODER_OUTPUT_RESOLUTION_RATIOS_COUNT,
        D3D12_FEATURE_VIDEO_ENCODER_PROFILE_LEVEL, D3D12_FEATURE_VIDEO_ENCODER_RATE_CONTROL_MODE,
        D3D12_FEATURE_VIDEO_ENCODER_RESOURCE_REQUIREMENTS, D3D12_FEATURE_VIDEO_ENCODER_SUPPORT,
        D3D12_VIDEO_ENCODER_CODEC, D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_DIRECT_MODES_DISABLED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_FLAG_ENABLE_CABAC_ENCODING,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_FLAG_USE_ADAPTIVE_8x8_TRANSFORM,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_FLAGS,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_SLICES_DEBLOCKING_MODE_0_ALL_LUMA_CHROMA_SLICE_BLOCK_EDGES_ALWAYS_FILTERED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_SLICES_DEBLOCKING_MODE_FLAG_0_ALL_LUMA_CHROMA_SLICE_BLOCK_EDGES_ALWAYS_FILTERED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC, D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_CUSIZE,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_CABAC_BYPASS_ALIGNMENT,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_ENABLE_LONG_TERM_REFERENCES,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_ENABLE_SAO_FILTER,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_ENABLE_TRANSFORM_SKIPPING,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_EXPLICIT_RDPCM,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_EXTENDED_PRECISION_PROCESSING,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_HIGH_PRECISION_OFFSETS,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_IMPLICIT_RDPCM,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_INTRA_SMOOTHING_DISABLED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_PERSISTENT_RICE_ADAPTATION,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_TRANSFORM_SKIP_CONTEXT,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_TRANSFORM_SKIP_ROTATION,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_USE_ASYMETRIC_MOTION_PARTITION,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAGS,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_TUSIZE, D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_0,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_H264,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_H264_FLAG_ADAPTIVE_8x8_TRANSFORM_ENCODING_SUPPORT,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_H264_FLAG_CABAC_ENCODING_SUPPORT,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_ASYMETRIC_MOTION_PARTITION_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_ASYMETRIC_MOTION_PARTITION_SUPPORT,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_CABAC_BYPASS_ALIGNMENT_ENABLED_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_CHROMA_QP_OFFSET_LIST_ENABLED_FLAG_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_CROSS_COMPONENT_PREDICTION_ENABLED_FLAG_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_EXPLICIT_RDPCM_ENABLED_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_EXTENDED_PRECISION_PROCESSING_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_HIGH_PRECISION_OFFSETS_ENABLED_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_IMPLICIT_RDPCM_ENABLED_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_INTRA_SMOOTHING_DISABLED_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_PERSISTENT_RICE_ADAPTATION_ENABLED_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_SAO_FILTER_SUPPORT,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_TRANSFORM_SKIP_CONTEXT_ENABLED_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_TRANSFORM_SKIP_ROTATION_ENABLED_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_TRANSFORM_SKIP_SUPPORT,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG1_SEPARATE_COLOUR_PLANE_REQUIRED,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC1,
        D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT,
        D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_0,
        D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_H264,
        D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_HEVC,
        D3D12_VIDEO_ENCODER_FRAME_SUBREGION_LAYOUT_MODE_FULL_FRAME,
        D3D12_VIDEO_ENCODER_INTRA_REFRESH_MODE_NONE, D3D12_VIDEO_ENCODER_PICTURE_RESOLUTION_RATIO_DESC,
        D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE, D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE_CBR,
        D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE_VBR, D3D12_VIDEO_ENCODER_SUPPORT_FLAG_GENERAL_SUPPORT_OK,
        D3D12_VIDEO_ENCODER_SUPPORT_FLAGS, ID3D12VideoDevice3,
    },
};

use super::{
    headers::HEVC_LAYOUTS,
    profile::Profile,
    references::Dpb,
    settings::{Rate, Settings, data_size, resolution},
    tools::{self, H264Tools, HevcSupport},
};
use crate::{error::WindowsError, host::encode::ltr::LTR_SLOTS};

#[derive(Debug, Clone, Copy)]
pub(crate) enum Tools {
    H264(H264Tools),
    Hevc { layout: HevcLayout, tools: HevcTools },
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Capabilities {
    pub(crate) settings: Settings,
    pub(crate) tools: Tools,
    pub(crate) rate_mode: D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE,
    pub(crate) min: Size,
    pub(crate) max: Size,
    pub(crate) multiple: Size,
    pub(crate) long_term: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Support {
    pub(crate) flags: D3D12_VIDEO_ENCODER_SUPPORT_FLAGS,
    pub(crate) settings: Settings,
    pub(crate) block: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Requirements {
    pub(crate) bitstream_alignment: u32,
    pub(crate) metadata_alignment: u32,
    pub(crate) metadata_size: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PictureControl {
    references: u32,
    long_term: u32,
    capacity: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Resolutions {
    min: Size,
    max: Size,
    multiple: Size,
}

pub(crate) fn probe(
    device: &ID3D12Device,
    video: &ID3D12VideoDevice3,
    profile: Profile,
    long_term: bool,
) -> Result<Capabilities, WindowsError> {
    let mut settings = Settings::new(profile);
    require(
        codec_supported(video, settings.codec()),
        "this codec with D3D12 video encode",
    )?;
    require(profile_supported(video, &settings), "this encode profile")?;
    require(
        input_supported(video, &settings) && writable(device, settings.format()),
        "this encoder input format",
    )?;
    let rate_mode =
        rate_mode(video, settings.codec()).ok_or(WindowsError::Unsupported("bitrate-capped rate control"))?;
    let resolutions =
        resolutions(video, settings.codec()).ok_or(WindowsError::Unsupported("encoder resolutions"))?;
    let pictures =
        picture_control(video, &settings).ok_or(WindowsError::Unsupported("encoder picture control"))?;
    require(pictures.references >= 1, "predicted frames")?;
    let long_term = long_term && profile.long_term_references() && holds_long_term(pictures);
    let tools = if settings.h264() {
        h264_tools(video, &mut settings)?
    } else {
        hevc_tools(video, &mut settings, long_term)?
    };
    Ok(Capabilities {
        settings,
        tools,
        rate_mode,
        min: resolutions.min,
        max: resolutions.max,
        multiple: resolutions.multiple,
        long_term,
    })
}

pub(crate) fn support(
    video: &ID3D12VideoDevice3,
    capabilities: &Capabilities,
    target: Size,
    rate: &Rate,
) -> Option<Support> {
    let settings = capabilities.settings;
    let mut suggested = settings;
    let (suggested_profile, suggested_level) = suggested.outputs();
    let resolutions = [resolution(target)];
    let mut limits = [D3D12_FEATURE_DATA_VIDEO_ENCODER_RESOLUTION_SUPPORT_LIMITS::default()];
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_SUPPORT {
        NodeIndex: 0,
        Codec: settings.codec(),
        InputFormat: settings.format(),
        CodecConfiguration: settings.configuration(),
        CodecGopSequence: settings.gop(),
        RateControl: rate.desc(),
        IntraRefresh: D3D12_VIDEO_ENCODER_INTRA_REFRESH_MODE_NONE,
        SubregionFrameEncoding: D3D12_VIDEO_ENCODER_FRAME_SUBREGION_LAYOUT_MODE_FULL_FRAME,
        ResolutionsListCount: 1,
        pResolutionList: resolutions.as_ptr(),
        MaxReferenceFramesInDPB: count(Dpb::references(capabilities.long_term)),
        SuggestedProfile: suggested_profile,
        SuggestedLevel: suggested_level,
        pResolutionDependentSupport: limits.as_mut_ptr(),
        ..Default::default()
    };
    let supported = query(video, D3D12_FEATURE_VIDEO_ENCODER_SUPPORT, &mut data)
        && data
            .SupportFlags
            .contains(D3D12_VIDEO_ENCODER_SUPPORT_FLAG_GENERAL_SUPPORT_OK);
    if !supported {
        tracing::debug!(
            validation = data.ValidationFlags.0,
            "D3D12 video encode rejected the configuration"
        );
        return None;
    }
    let mut chosen = settings;
    chosen.h264_level = suggested.h264_level;
    chosen.hevc_level = suggested.hevc_level;
    Some(Support {
        flags: data.SupportFlags,
        settings: chosen,
        block: limits[0].SubregionBlockPixelsSize,
    })
}

pub(crate) fn requirements(
    video: &ID3D12VideoDevice3,
    settings: &Settings,
    target: Size,
) -> Option<Requirements> {
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_RESOURCE_REQUIREMENTS {
        NodeIndex: 0,
        Codec: settings.codec(),
        Profile: settings.profile_desc(),
        InputFormat: settings.format(),
        PictureTargetResolution: resolution(target),
        ..Default::default()
    };
    (query(
        video,
        D3D12_FEATURE_VIDEO_ENCODER_RESOURCE_REQUIREMENTS,
        &mut data,
    ) && data.IsSupported.as_bool())
    .then_some(Requirements {
        bitstream_alignment: data.CompressedBitstreamBufferAccessAlignment,
        metadata_alignment: data.EncoderMetadataBufferAccessAlignment,
        metadata_size: data.MaxEncoderOutputMetadataBufferSize,
    })
}

fn query<T>(video: &ID3D12VideoDevice3, feature: D3D12_FEATURE_VIDEO, data: &mut T) -> bool {
    let answered =
        unsafe { video.CheckFeatureSupport(feature, ptr::from_mut(data).cast::<c_void>(), data_size::<T>()) };
    if let Err(error) = &answered {
        tracing::debug!(feature = feature.0, %error, "D3D12 video encode capability query failed");
    }
    answered.is_ok()
}

const fn require(condition: bool, what: &'static str) -> Result<(), WindowsError> {
    if condition {
        Ok(())
    } else {
        Err(WindowsError::Unsupported(what))
    }
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn codec_supported(video: &ID3D12VideoDevice3, codec: D3D12_VIDEO_ENCODER_CODEC) -> bool {
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_CODEC {
        NodeIndex: 0,
        Codec: codec,
        ..Default::default()
    };
    query(video, D3D12_FEATURE_VIDEO_ENCODER_CODEC, &mut data) && data.IsSupported.as_bool()
}

fn profile_supported(video: &ID3D12VideoDevice3, settings: &Settings) -> bool {
    let mut lowest = *settings;
    let mut highest = *settings;
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_PROFILE_LEVEL {
        NodeIndex: 0,
        Codec: settings.codec(),
        Profile: settings.profile_desc(),
        MinSupportedLevel: lowest.outputs().1,
        MaxSupportedLevel: highest.outputs().1,
        ..Default::default()
    };
    query(video, D3D12_FEATURE_VIDEO_ENCODER_PROFILE_LEVEL, &mut data) && data.IsSupported.as_bool()
}

fn input_supported(video: &ID3D12VideoDevice3, settings: &Settings) -> bool {
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_INPUT_FORMAT {
        NodeIndex: 0,
        Codec: settings.codec(),
        Profile: settings.profile_desc(),
        Format: settings.format(),
        ..Default::default()
    };
    query(video, D3D12_FEATURE_VIDEO_ENCODER_INPUT_FORMAT, &mut data) && data.IsSupported.as_bool()
}

fn writable(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut data = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: format,
        ..Default::default()
    };
    let answered = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_FORMAT_SUPPORT,
            ptr::from_mut(&mut data).cast::<c_void>(),
            data_size::<D3D12_FEATURE_DATA_FORMAT_SUPPORT>(),
        )
    };
    answered.is_ok()
        && data
            .Support1
            .contains(D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW)
}

fn rate_mode(
    video: &ID3D12VideoDevice3,
    codec: D3D12_VIDEO_ENCODER_CODEC,
) -> Option<D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE> {
    [
        D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE_VBR,
        D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE_CBR,
    ]
    .into_iter()
    .find(|mode| {
        let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_RATE_CONTROL_MODE {
            NodeIndex: 0,
            Codec: codec,
            RateControlMode: *mode,
            ..Default::default()
        };
        query(video, D3D12_FEATURE_VIDEO_ENCODER_RATE_CONTROL_MODE, &mut data) && data.IsSupported.as_bool()
    })
}

fn resolutions(video: &ID3D12VideoDevice3, codec: D3D12_VIDEO_ENCODER_CODEC) -> Option<Resolutions> {
    let mut ratios_count = D3D12_FEATURE_DATA_VIDEO_ENCODER_OUTPUT_RESOLUTION_RATIOS_COUNT {
        NodeIndex: 0,
        Codec: codec,
        ..Default::default()
    };
    if !query(
        video,
        D3D12_FEATURE_VIDEO_ENCODER_OUTPUT_RESOLUTION_RATIOS_COUNT,
        &mut ratios_count,
    ) {
        return None;
    }
    let length = usize::try_from(ratios_count.ResolutionRatiosCount).ok()?;
    let mut ratios = vec![D3D12_VIDEO_ENCODER_PICTURE_RESOLUTION_RATIO_DESC::default(); length];
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_OUTPUT_RESOLUTION {
        NodeIndex: 0,
        Codec: codec,
        ResolutionRatiosCount: ratios_count.ResolutionRatiosCount,
        pResolutionRatios: ratios.as_mut_ptr(),
        ..Default::default()
    };
    (query(video, D3D12_FEATURE_VIDEO_ENCODER_OUTPUT_RESOLUTION, &mut data) && data.IsSupported.as_bool())
        .then(|| Resolutions {
            min: Size::new(
                data.MinResolutionSupported.Width,
                data.MinResolutionSupported.Height,
            ),
            max: Size::new(
                data.MaxResolutionSupported.Width,
                data.MaxResolutionSupported.Height,
            ),
            multiple: Size::new(
                data.ResolutionWidthMultipleRequirement,
                data.ResolutionHeightMultipleRequirement,
            ),
        })
}

fn picture_control(video: &ID3D12VideoDevice3, settings: &Settings) -> Option<PictureControl> {
    let mut h264 = D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_H264::default();
    let mut hevc = D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_HEVC::default();
    let support = if settings.h264() {
        D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT {
            DataSize: data_size::<D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_H264>(),
            Anonymous: D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_0 {
                pH264Support: &raw mut h264,
            },
        }
    } else {
        D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT {
            DataSize: data_size::<D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_HEVC>(),
            Anonymous: D3D12_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT_0 {
                pHEVCSupport: &raw mut hevc,
            },
        }
    };
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT {
        NodeIndex: 0,
        Codec: settings.codec(),
        Profile: settings.profile_desc(),
        PictureSupport: support,
        ..Default::default()
    };
    if !(query(
        video,
        D3D12_FEATURE_VIDEO_ENCODER_CODEC_PICTURE_CONTROL_SUPPORT,
        &mut data,
    ) && data.IsSupported.as_bool())
    {
        return None;
    }
    Some(if settings.h264() {
        PictureControl {
            references: h264.MaxL0ReferencesForP,
            long_term: h264.MaxLongTermReferences,
            capacity: h264.MaxDPBCapacity,
        }
    } else {
        PictureControl {
            references: hevc.MaxL0ReferencesForP,
            long_term: hevc.MaxLongTermReferences,
            capacity: hevc.MaxDPBCapacity,
        }
    })
}

fn holds_long_term(pictures: PictureControl) -> bool {
    pictures.long_term >= count(LTR_SLOTS) && pictures.capacity >= count(Dpb::references(true))
}

fn h264_tools(video: &ID3D12VideoDevice3, settings: &mut Settings) -> Result<Tools, WindowsError> {
    let mut limits = D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_H264::default();
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT {
        NodeIndex: 0,
        Codec: settings.codec(),
        Profile: settings.profile_desc(),
        CodecSupportLimits: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT {
            DataSize: data_size::<D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_H264>(),
            Anonymous: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_0 {
                pH264Support: &raw mut limits,
            },
        },
        ..Default::default()
    };
    let supported = query(
        video,
        D3D12_FEATURE_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT,
        &mut data,
    ) && data.IsSupported.as_bool();
    let chosen = tools::h264_tools(
        limits.SupportFlags.0,
        limits.DisableDeblockingFilterSupportedModes.0,
    )
    .filter(|_| supported)
    .ok_or(WindowsError::Unsupported("this H.264 configuration"))?;
    settings.h264_config = D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264 {
        ConfigurationFlags: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_FLAGS(tools::h264_configuration_flags(chosen)),
        DirectModeConfig: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_DIRECT_MODES_DISABLED,
        DisableDeblockingFilterConfig:
            D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_SLICES_DEBLOCKING_MODE_0_ALL_LUMA_CHROMA_SLICE_BLOCK_EDGES_ALWAYS_FILTERED,
    };
    Ok(Tools::H264(chosen))
}

fn hevc_tools(
    video: &ID3D12VideoDevice3,
    settings: &mut Settings,
    long_term: bool,
) -> Result<Tools, WindowsError> {
    let range_extensions = matches!(settings.profile, Profile::HevcMain444);
    for layout in HEVC_LAYOUTS {
        let Some(limits) = hevc_layout_support(video, settings, layout, range_extensions) else {
            continue;
        };
        let support = HevcSupport {
            flags: limits.SupportFlags.0,
            flags1: limits.SupportFlags1.0,
            transform_skip_sizes: limits.allowed_log2_max_transform_skip_block_size_minus2_values,
            sao_luma_scales: limits.allowed_log2_sao_offset_scale_luma_values,
            sao_chroma_scales: limits.allowed_log2_sao_offset_scale_chroma_values,
        };
        if let Some(chosen) = tools::hevc_tools(support, range_extensions, long_term) {
            settings.hevc_config = hevc_configuration(layout, chosen);
            return Ok(Tools::Hevc {
                layout,
                tools: chosen,
            });
        }
    }
    Err(WindowsError::Unsupported("an HEVC coding block layout"))
}

fn hevc_layout_support(
    video: &ID3D12VideoDevice3,
    settings: &Settings,
    layout: HevcLayout,
    range_extensions: bool,
) -> Option<D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC1> {
    let mut limits = D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC1 {
        MinLumaCodingUnitSize: coding_unit(layout.min_cu_log2),
        MaxLumaCodingUnitSize: coding_unit(layout.max_cu_log2),
        MinLumaTransformUnitSize: transform_unit(layout.min_tu_log2),
        MaxLumaTransformUnitSize: transform_unit(layout.max_tu_log2),
        max_transform_hierarchy_depth_inter: layout.depth_inter,
        max_transform_hierarchy_depth_intra: layout.depth_intra,
        ..Default::default()
    };
    let size = if range_extensions {
        data_size::<D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC1>()
    } else {
        data_size::<D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC>()
    };
    let mut data = D3D12_FEATURE_DATA_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT {
        NodeIndex: 0,
        Codec: settings.codec(),
        Profile: settings.profile_desc(),
        CodecSupportLimits: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT {
            DataSize: size,
            Anonymous: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_0 {
                pHEVCSupport1: &raw mut limits,
            },
        },
        ..Default::default()
    };
    (query(
        video,
        D3D12_FEATURE_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT,
        &mut data,
    ) && data.IsSupported.as_bool())
    .then_some(limits)
}

fn hevc_configuration(layout: HevcLayout, chosen: HevcTools) -> D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC {
    D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC {
        ConfigurationFlags: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAGS(
            tools::hevc_configuration_flags(chosen),
        ),
        MinLumaCodingUnitSize: coding_unit(layout.min_cu_log2),
        MaxLumaCodingUnitSize: coding_unit(layout.max_cu_log2),
        MinLumaTransformUnitSize: transform_unit(layout.min_tu_log2),
        MaxLumaTransformUnitSize: transform_unit(layout.max_tu_log2),
        max_transform_hierarchy_depth_inter: layout.depth_inter,
        max_transform_hierarchy_depth_intra: layout.depth_intra,
    }
}

fn coding_unit(log2: u8) -> D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_CUSIZE {
    D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_CUSIZE(i32::from(log2) - 3)
}

fn transform_unit(log2: u8) -> D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_TUSIZE {
    D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_TUSIZE(i32::from(log2) - 2)
}

const _: () = {
    assert!(
        tools::HEVC_SUPPORT_SAO
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_SAO_FILTER_SUPPORT.0
    );
    assert!(
        tools::HEVC_SUPPORT_AMP
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_ASYMETRIC_MOTION_PARTITION_SUPPORT.0
    );
    assert!(
        tools::HEVC_REQUIRES_AMP
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_ASYMETRIC_MOTION_PARTITION_REQUIRED
                .0
    );
    assert!(
        tools::HEVC_SUPPORT_TRANSFORM_SKIP
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_TRANSFORM_SKIP_SUPPORT.0
    );
    assert!(
        tools::HEVC_REQUIRES_TRANSFORM_SKIP_ROTATION
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_TRANSFORM_SKIP_ROTATION_ENABLED_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_TRANSFORM_SKIP_CONTEXT
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_TRANSFORM_SKIP_CONTEXT_ENABLED_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_IMPLICIT_RDPCM
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_IMPLICIT_RDPCM_ENABLED_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_EXPLICIT_RDPCM
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_EXPLICIT_RDPCM_ENABLED_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_EXTENDED_PRECISION
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_EXTENDED_PRECISION_PROCESSING_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_INTRA_SMOOTHING_DISABLED
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_INTRA_SMOOTHING_DISABLED_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_HIGH_PRECISION_OFFSETS
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_HIGH_PRECISION_OFFSETS_ENABLED_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_PERSISTENT_RICE_ADAPTATION
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_PERSISTENT_RICE_ADAPTATION_ENABLED_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_CABAC_BYPASS_ALIGNMENT
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_CABAC_BYPASS_ALIGNMENT_ENABLED_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_CROSS_COMPONENT_PREDICTION
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_CROSS_COMPONENT_PREDICTION_ENABLED_FLAG_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_CHROMA_QP_OFFSET_LIST
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG_CHROMA_QP_OFFSET_LIST_ENABLED_FLAG_REQUIRED.0
    );
    assert!(
        tools::HEVC_REQUIRES_SEPARATE_COLOUR_PLANE
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_HEVC_FLAG1_SEPARATE_COLOUR_PLANE_REQUIRED.0
    );
    assert!(tools::HEVC_CONFIG_SAO == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_ENABLE_SAO_FILTER.0);
    assert!(
        tools::HEVC_CONFIG_LONG_TERM
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_ENABLE_LONG_TERM_REFERENCES.0
    );
    assert!(
        tools::HEVC_CONFIG_AMP
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_USE_ASYMETRIC_MOTION_PARTITION.0
    );
    assert!(
        tools::HEVC_CONFIG_TRANSFORM_SKIP
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_ENABLE_TRANSFORM_SKIPPING.0
    );
    assert!(
        tools::HEVC_CONFIG_TRANSFORM_SKIP_ROTATION
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_TRANSFORM_SKIP_ROTATION.0
    );
    assert!(
        tools::HEVC_CONFIG_TRANSFORM_SKIP_CONTEXT
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_TRANSFORM_SKIP_CONTEXT.0
    );
    assert!(
        tools::HEVC_CONFIG_IMPLICIT_RDPCM
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_IMPLICIT_RDPCM.0
    );
    assert!(
        tools::HEVC_CONFIG_EXPLICIT_RDPCM
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_EXPLICIT_RDPCM.0
    );
    assert!(
        tools::HEVC_CONFIG_EXTENDED_PRECISION
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_EXTENDED_PRECISION_PROCESSING.0
    );
    assert!(
        tools::HEVC_CONFIG_INTRA_SMOOTHING_DISABLED
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_INTRA_SMOOTHING_DISABLED.0
    );
    assert!(
        tools::HEVC_CONFIG_HIGH_PRECISION_OFFSETS
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_HIGH_PRECISION_OFFSETS.0
    );
    assert!(
        tools::HEVC_CONFIG_PERSISTENT_RICE_ADAPTATION
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_PERSISTENT_RICE_ADAPTATION.0
    );
    assert!(
        tools::HEVC_CONFIG_CABAC_BYPASS_ALIGNMENT
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC_FLAG_CABAC_BYPASS_ALIGNMENT.0
    );
    assert!(
        tools::H264_SUPPORT_CABAC
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_H264_FLAG_CABAC_ENCODING_SUPPORT.0
    );
    assert!(
        tools::H264_SUPPORT_TRANSFORM_8X8
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_SUPPORT_H264_FLAG_ADAPTIVE_8x8_TRANSFORM_ENCODING_SUPPORT.0
    );
    assert!(
        tools::H264_DEBLOCK_ALL_EDGES
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_SLICES_DEBLOCKING_MODE_FLAG_0_ALL_LUMA_CHROMA_SLICE_BLOCK_EDGES_ALWAYS_FILTERED.0
    );
    assert!(
        tools::H264_CONFIG_CABAC == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_FLAG_ENABLE_CABAC_ENCODING.0
    );
    assert!(
        tools::H264_CONFIG_TRANSFORM_8X8
            == D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264_FLAG_USE_ADAPTIVE_8x8_TRANSFORM.0
    );
};
