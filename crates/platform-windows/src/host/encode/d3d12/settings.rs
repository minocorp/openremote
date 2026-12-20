use std::ptr;

use windows::Win32::{
    Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_NV12, DXGI_RATIONAL},
    Media::MediaFoundation::{
        D3D12_VIDEO_ENCODER_CODEC, D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_0, D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264,
        D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC, D3D12_VIDEO_ENCODER_CODEC_H264,
        D3D12_VIDEO_ENCODER_CODEC_HEVC, D3D12_VIDEO_ENCODER_LEVEL_SETTING,
        D3D12_VIDEO_ENCODER_LEVEL_SETTING_0, D3D12_VIDEO_ENCODER_LEVEL_TIER_CONSTRAINTS_HEVC,
        D3D12_VIDEO_ENCODER_LEVELS_H264, D3D12_VIDEO_ENCODER_PICTURE_RESOLUTION_DESC,
        D3D12_VIDEO_ENCODER_PROFILE_DESC, D3D12_VIDEO_ENCODER_PROFILE_DESC_0,
        D3D12_VIDEO_ENCODER_PROFILE_H264, D3D12_VIDEO_ENCODER_PROFILE_H264_HIGH,
        D3D12_VIDEO_ENCODER_PROFILE_HEVC, D3D12_VIDEO_ENCODER_PROFILE_HEVC_MAIN,
        D3D12_VIDEO_ENCODER_PROFILE_HEVC_MAIN_444, D3D12_VIDEO_ENCODER_RATE_CONTROL,
        D3D12_VIDEO_ENCODER_RATE_CONTROL_CBR, D3D12_VIDEO_ENCODER_RATE_CONTROL_CONFIGURATION_PARAMS,
        D3D12_VIDEO_ENCODER_RATE_CONTROL_CONFIGURATION_PARAMS_0,
        D3D12_VIDEO_ENCODER_RATE_CONTROL_FLAG_ENABLE_VBV_SIZES, D3D12_VIDEO_ENCODER_RATE_CONTROL_FLAG_NONE,
        D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE, D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE_VBR,
        D3D12_VIDEO_ENCODER_RATE_CONTROL_VBR, D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE,
        D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_0, D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_H264,
        D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_HEVC,
    },
};

use openremote_media::Size;

use super::{profile::Profile, rate::RateTargets, references::LOG2_MAX_ORDER};

const H264_POC_FROM_FRAME_NUM: u8 = 2;
const LOG2_MAX_ORDER_MINUS4: u8 = LOG2_MAX_ORDER - 4;

pub(crate) fn data_size<T>() -> u32 {
    u32::try_from(size_of::<T>()).unwrap_or(u32::MAX)
}

pub(crate) const fn resolution(size: Size) -> D3D12_VIDEO_ENCODER_PICTURE_RESOLUTION_DESC {
    D3D12_VIDEO_ENCODER_PICTURE_RESOLUTION_DESC {
        Width: size.w,
        Height: size.h,
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Settings {
    pub(crate) profile: Profile,
    h264_profile: D3D12_VIDEO_ENCODER_PROFILE_H264,
    hevc_profile: D3D12_VIDEO_ENCODER_PROFILE_HEVC,
    pub(crate) h264_config: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264,
    pub(crate) hevc_config: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC,
    h264_gop: D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_H264,
    hevc_gop: D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_HEVC,
    pub(crate) h264_level: D3D12_VIDEO_ENCODER_LEVELS_H264,
    pub(crate) hevc_level: D3D12_VIDEO_ENCODER_LEVEL_TIER_CONSTRAINTS_HEVC,
}

impl Settings {
    pub(crate) fn new(profile: Profile) -> Self {
        Self {
            profile,
            h264_profile: D3D12_VIDEO_ENCODER_PROFILE_H264_HIGH,
            hevc_profile: if matches!(profile, Profile::HevcMain444) {
                D3D12_VIDEO_ENCODER_PROFILE_HEVC_MAIN_444
            } else {
                D3D12_VIDEO_ENCODER_PROFILE_HEVC_MAIN
            },
            h264_config: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264::default(),
            hevc_config: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC::default(),
            h264_gop: D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_H264 {
                GOPLength: 0,
                PPicturePeriod: 1,
                pic_order_cnt_type: H264_POC_FROM_FRAME_NUM,
                log2_max_frame_num_minus4: LOG2_MAX_ORDER_MINUS4,
                log2_max_pic_order_cnt_lsb_minus4: LOG2_MAX_ORDER_MINUS4,
            },
            hevc_gop: D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_HEVC {
                GOPLength: 0,
                PPicturePeriod: 1,
                log2_max_pic_order_cnt_lsb_minus4: LOG2_MAX_ORDER_MINUS4,
            },
            h264_level: D3D12_VIDEO_ENCODER_LEVELS_H264::default(),
            hevc_level: D3D12_VIDEO_ENCODER_LEVEL_TIER_CONSTRAINTS_HEVC::default(),
        }
    }

    pub(crate) const fn h264(&self) -> bool {
        matches!(self.profile, Profile::H264High)
    }

    pub(crate) const fn codec(&self) -> D3D12_VIDEO_ENCODER_CODEC {
        if self.h264() {
            D3D12_VIDEO_ENCODER_CODEC_H264
        } else {
            D3D12_VIDEO_ENCODER_CODEC_HEVC
        }
    }

    pub(crate) const fn format(&self) -> DXGI_FORMAT {
        if matches!(self.profile, Profile::HevcMain444) {
            DXGI_FORMAT_AYUV
        } else {
            DXGI_FORMAT_NV12
        }
    }

    pub(crate) fn profile_desc(&self) -> D3D12_VIDEO_ENCODER_PROFILE_DESC {
        profile_setting(
            self.h264(),
            ptr::from_ref(&self.h264_profile).cast_mut(),
            ptr::from_ref(&self.hevc_profile).cast_mut(),
        )
    }

    pub(crate) fn configuration(&self) -> D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION {
        if self.h264() {
            D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION {
                DataSize: data_size::<D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_H264>(),
                Anonymous: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_0 {
                    pH264Config: ptr::from_ref(&self.h264_config).cast_mut(),
                },
            }
        } else {
            D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION {
                DataSize: data_size::<D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_HEVC>(),
                Anonymous: D3D12_VIDEO_ENCODER_CODEC_CONFIGURATION_0 {
                    pHEVCConfig: ptr::from_ref(&self.hevc_config).cast_mut(),
                },
            }
        }
    }

    pub(crate) fn gop(&self) -> D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE {
        if self.h264() {
            D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE {
                DataSize: data_size::<D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_H264>(),
                Anonymous: D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_0 {
                    pH264GroupOfPictures: ptr::from_ref(&self.h264_gop).cast_mut(),
                },
            }
        } else {
            D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE {
                DataSize: data_size::<D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_HEVC>(),
                Anonymous: D3D12_VIDEO_ENCODER_SEQUENCE_GOP_STRUCTURE_0 {
                    pHEVCGroupOfPictures: ptr::from_ref(&self.hevc_gop).cast_mut(),
                },
            }
        }
    }

    pub(crate) fn level(&self) -> D3D12_VIDEO_ENCODER_LEVEL_SETTING {
        level_setting(
            self.h264(),
            ptr::from_ref(&self.h264_level).cast_mut(),
            ptr::from_ref(&self.hevc_level).cast_mut(),
        )
    }

    pub(crate) fn outputs(
        &mut self,
    ) -> (
        D3D12_VIDEO_ENCODER_PROFILE_DESC,
        D3D12_VIDEO_ENCODER_LEVEL_SETTING,
    ) {
        let h264 = self.h264();
        (
            profile_setting(h264, &raw mut self.h264_profile, &raw mut self.hevc_profile),
            level_setting(h264, &raw mut self.h264_level, &raw mut self.hevc_level),
        )
    }

    pub(crate) const fn level_index(&self) -> i32 {
        if self.h264() {
            self.h264_level.0
        } else {
            self.hevc_level.Level.0
        }
    }
}

fn profile_setting(
    h264: bool,
    h264_profile: *mut D3D12_VIDEO_ENCODER_PROFILE_H264,
    hevc_profile: *mut D3D12_VIDEO_ENCODER_PROFILE_HEVC,
) -> D3D12_VIDEO_ENCODER_PROFILE_DESC {
    if h264 {
        D3D12_VIDEO_ENCODER_PROFILE_DESC {
            DataSize: data_size::<D3D12_VIDEO_ENCODER_PROFILE_H264>(),
            Anonymous: D3D12_VIDEO_ENCODER_PROFILE_DESC_0 {
                pH264Profile: h264_profile,
            },
        }
    } else {
        D3D12_VIDEO_ENCODER_PROFILE_DESC {
            DataSize: data_size::<D3D12_VIDEO_ENCODER_PROFILE_HEVC>(),
            Anonymous: D3D12_VIDEO_ENCODER_PROFILE_DESC_0 {
                pHEVCProfile: hevc_profile,
            },
        }
    }
}

fn level_setting(
    h264: bool,
    h264_level: *mut D3D12_VIDEO_ENCODER_LEVELS_H264,
    hevc_level: *mut D3D12_VIDEO_ENCODER_LEVEL_TIER_CONSTRAINTS_HEVC,
) -> D3D12_VIDEO_ENCODER_LEVEL_SETTING {
    if h264 {
        D3D12_VIDEO_ENCODER_LEVEL_SETTING {
            DataSize: data_size::<D3D12_VIDEO_ENCODER_LEVELS_H264>(),
            Anonymous: D3D12_VIDEO_ENCODER_LEVEL_SETTING_0 {
                pH264LevelSetting: h264_level,
            },
        }
    } else {
        D3D12_VIDEO_ENCODER_LEVEL_SETTING {
            DataSize: data_size::<D3D12_VIDEO_ENCODER_LEVEL_TIER_CONSTRAINTS_HEVC>(),
            Anonymous: D3D12_VIDEO_ENCODER_LEVEL_SETTING_0 {
                pHEVCLevelSetting: hevc_level,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Rate {
    mode: D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE,
    buffer_sizes: bool,
    vbr: D3D12_VIDEO_ENCODER_RATE_CONTROL_VBR,
    cbr: D3D12_VIDEO_ENCODER_RATE_CONTROL_CBR,
    fps: u32,
}

impl Rate {
    pub(crate) fn new(
        mode: D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE,
        buffer_sizes: bool,
        targets: RateTargets,
    ) -> Self {
        Self {
            mode,
            buffer_sizes,
            vbr: D3D12_VIDEO_ENCODER_RATE_CONTROL_VBR {
                TargetAvgBitRate: targets.bitrate,
                PeakBitRate: targets.bitrate,
                VBVCapacity: targets.buffer,
                InitialVBVFullness: targets.buffer,
                ..Default::default()
            },
            cbr: D3D12_VIDEO_ENCODER_RATE_CONTROL_CBR {
                TargetBitRate: targets.bitrate,
                VBVCapacity: targets.buffer,
                InitialVBVFullness: targets.buffer,
                ..Default::default()
            },
            fps: targets.fps,
        }
    }

    pub(crate) fn retarget(self, targets: RateTargets) -> Self {
        Self::new(self.mode, self.buffer_sizes, targets)
    }

    pub(crate) fn desc(&self) -> D3D12_VIDEO_ENCODER_RATE_CONTROL {
        let params = if self.mode == D3D12_VIDEO_ENCODER_RATE_CONTROL_MODE_VBR {
            D3D12_VIDEO_ENCODER_RATE_CONTROL_CONFIGURATION_PARAMS {
                DataSize: data_size::<D3D12_VIDEO_ENCODER_RATE_CONTROL_VBR>(),
                Anonymous: D3D12_VIDEO_ENCODER_RATE_CONTROL_CONFIGURATION_PARAMS_0 {
                    pConfiguration_VBR: &raw const self.vbr,
                },
            }
        } else {
            D3D12_VIDEO_ENCODER_RATE_CONTROL_CONFIGURATION_PARAMS {
                DataSize: data_size::<D3D12_VIDEO_ENCODER_RATE_CONTROL_CBR>(),
                Anonymous: D3D12_VIDEO_ENCODER_RATE_CONTROL_CONFIGURATION_PARAMS_0 {
                    pConfiguration_CBR: &raw const self.cbr,
                },
            }
        };
        D3D12_VIDEO_ENCODER_RATE_CONTROL {
            Mode: self.mode,
            Flags: if self.buffer_sizes {
                D3D12_VIDEO_ENCODER_RATE_CONTROL_FLAG_ENABLE_VBV_SIZES
            } else {
                D3D12_VIDEO_ENCODER_RATE_CONTROL_FLAG_NONE
            },
            ConfigParams: params,
            TargetFrameRate: DXGI_RATIONAL {
                Numerator: self.fps,
                Denominator: 1,
            },
        }
    }
}
