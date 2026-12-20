use std::ffi::c_void;

use openremote_media::{DecodeCap, Size};
use windows::Win32::{
    Graphics::{
        Direct3D12::ID3D12Device,
        Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_NV12, DXGI_RATIONAL},
    },
    Media::MediaFoundation::{
        D3D12_BITSTREAM_ENCRYPTION_TYPE_NONE, D3D12_FEATURE_DATA_VIDEO_DECODE_SUPPORT,
        D3D12_FEATURE_VIDEO_DECODE_SUPPORT, D3D12_VIDEO_DECODE_CONFIGURATION,
        D3D12_VIDEO_DECODE_CONFIGURATION_FLAG_HEIGHT_ALIGNMENT_MULTIPLE_32_REQUIRED,
        D3D12_VIDEO_DECODE_CONFIGURATION_FLAG_REFERENCE_ONLY_ALLOCATIONS_REQUIRED,
        D3D12_VIDEO_DECODE_PROFILE_H264, D3D12_VIDEO_DECODE_PROFILE_HEVC_MAIN,
        D3D12_VIDEO_DECODE_PROFILE_HEVC_MAIN_444, D3D12_VIDEO_DECODE_SUPPORT_FLAG_SUPPORTED,
        D3D12_VIDEO_DECODE_TIER_2, D3D12_VIDEO_FRAME_CODED_INTERLACE_TYPE_NONE, ID3D12VideoDevice,
    },
};
use windows_core::Interface;

use super::profile::{PROBE_SIZES, Profile};
use crate::error::{OsContext, WindowsError};

const PROBE_RATE: DXGI_RATIONAL = DXGI_RATIONAL {
    Numerator: 60,
    Denominator: 1,
};
const BIT_DEPTH: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Support {
    pub(crate) reference_only: bool,
    pub(crate) height_multiple_of_32: bool,
}

pub(crate) fn configuration(profile: Profile) -> D3D12_VIDEO_DECODE_CONFIGURATION {
    let guid = match profile {
        Profile::HevcMain => D3D12_VIDEO_DECODE_PROFILE_HEVC_MAIN,
        Profile::HevcMain444 => D3D12_VIDEO_DECODE_PROFILE_HEVC_MAIN_444,
        Profile::H264 => D3D12_VIDEO_DECODE_PROFILE_H264,
    };
    D3D12_VIDEO_DECODE_CONFIGURATION {
        DecodeProfile: guid,
        BitstreamEncryption: D3D12_BITSTREAM_ENCRYPTION_TYPE_NONE,
        InterlaceType: D3D12_VIDEO_FRAME_CODED_INTERLACE_TYPE_NONE,
    }
}

pub(crate) fn output_format(profile: Profile) -> DXGI_FORMAT {
    match profile {
        Profile::HevcMain444 => DXGI_FORMAT_AYUV,
        Profile::HevcMain | Profile::H264 => DXGI_FORMAT_NV12,
    }
}

pub(crate) fn support(
    video: &ID3D12VideoDevice,
    profile: Profile,
    size: Size,
    rate: DXGI_RATIONAL,
) -> Result<Option<Support>, WindowsError> {
    let mut data = D3D12_FEATURE_DATA_VIDEO_DECODE_SUPPORT {
        NodeIndex: 0,
        Configuration: configuration(profile),
        Width: size.w,
        Height: size.h,
        DecodeFormat: output_format(profile),
        FrameRate: rate,
        ..D3D12_FEATURE_DATA_VIDEO_DECODE_SUPPORT::default()
    };
    check_feature(video, &mut data)?;
    let usable = data
        .SupportFlags
        .contains(D3D12_VIDEO_DECODE_SUPPORT_FLAG_SUPPORTED)
        && data.DecodeTier.0 >= D3D12_VIDEO_DECODE_TIER_2.0;
    Ok(usable.then_some(Support {
        reference_only: data
            .ConfigurationFlags
            .contains(D3D12_VIDEO_DECODE_CONFIGURATION_FLAG_REFERENCE_ONLY_ALLOCATIONS_REQUIRED),
        height_multiple_of_32: data
            .ConfigurationFlags
            .contains(D3D12_VIDEO_DECODE_CONFIGURATION_FLAG_HEIGHT_ALIGNMENT_MULTIPLE_32_REQUIRED),
    }))
}

fn check_feature(
    video: &ID3D12VideoDevice,
    data: &mut D3D12_FEATURE_DATA_VIDEO_DECODE_SUPPORT,
) -> Result<(), WindowsError> {
    let size = u32::try_from(size_of::<D3D12_FEATURE_DATA_VIDEO_DECODE_SUPPORT>())
        .map_err(|_| WindowsError::Unsupported("video decode support queries"))?;
    unsafe {
        video.CheckFeatureSupport(
            D3D12_FEATURE_VIDEO_DECODE_SUPPORT,
            std::ptr::from_mut(data).cast::<c_void>(),
            size,
        )
    }
    .os("ID3D12VideoDevice::CheckFeatureSupport")
}

pub(crate) fn video_device(device: &ID3D12Device) -> Result<ID3D12VideoDevice, WindowsError> {
    device
        .cast()
        .os("ID3D12Device::QueryInterface(ID3D12VideoDevice)")
}

pub(crate) fn decode_caps(device: &ID3D12Device) -> Vec<DecodeCap> {
    let Ok(video) = video_device(device) else {
        return Vec::new();
    };
    Profile::ALL
        .into_iter()
        .filter_map(|profile| largest_size(&video, profile).map(|max| cap(profile, max)))
        .collect()
}

fn largest_size(video: &ID3D12VideoDevice, profile: Profile) -> Option<Size> {
    PROBE_SIZES
        .into_iter()
        .find(|&size| matches!(support(video, profile, size, PROBE_RATE), Ok(Some(_))))
}

fn cap(profile: Profile, max: Size) -> DecodeCap {
    DecodeCap {
        codec: profile.codec(),
        chroma: profile.chroma(),
        bit_depth: BIT_DEPTH,
        max,
    }
}
