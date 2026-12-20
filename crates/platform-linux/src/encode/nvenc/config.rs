use super::{
    api::{h264_of, hevc_of},
    format::{self, colour},
    sys,
};
use crate::encode::{EncoderConfig, rate::RateControl};
use openremote_media::{Codec, bitstream::chroma_format_idc};

const SLICE_MODE_COUNT: u32 = 3;
const SLICE_COUNT: u32 = 1;
const REFERENCE_FRAMES: u32 = 1;
const TIMING_TICKS: u32 = 1;
const H264_TICKS_PER_FRAME: u32 = 2;

pub(super) fn apply_rate(config: &mut sys::NV_ENC_CONFIG, rate: RateControl) {
    let control = &mut config.rcParams;
    control.rateControlMode = sys::_NV_ENC_PARAMS_RC_MODE_NV_ENC_PARAMS_RC_VBR;
    control.averageBitRate = rate.bitrate;
    control.maxBitRate = rate.bitrate;
    control.vbvBufferSize = rate.vbv_bits;
    control.vbvInitialDelay = rate.vbv_bits;
    control.lookaheadDepth = 0;
    control.set_enableLookahead(0);
    control.set_zeroReorderDelay(1);
}

pub(super) fn tune(
    mut config: sys::NV_ENC_CONFIG,
    wanted: EncoderConfig,
    rate: RateControl,
) -> sys::NV_ENC_CONFIG {
    config.version = format::CONFIG_VERSION;
    config.profileGUID = format::profile_guid(wanted.codec, wanted.chroma);
    config.gopLength = format::INFINITE_GOP;
    config.frameIntervalP = 1;
    apply_rate(&mut config, rate);
    let signal = colour(wanted.color);
    match wanted.codec {
        Codec::H264 => {
            let mut codec = h264_of(&config);
            codec.idrPeriod = format::INFINITE_GOP;
            codec.sliceMode = SLICE_MODE_COUNT;
            codec.sliceModeData = SLICE_COUNT;
            codec.maxNumRefFrames = REFERENCE_FRAMES;
            codec.chromaFormatIDC = chroma_format_idc(wanted.chroma);
            codec.set_repeatSPSPPS(1);
            codec.set_enableLTR(0);
            codec.set_enableIntraRefresh(0);
            codec.set_outputAUD(0);
            let vui = &mut codec.h264VUIParameters;
            vui.videoSignalTypePresentFlag = 1;
            vui.videoFormat = signal.video_format;
            vui.videoFullRangeFlag = 0;
            vui.colourDescriptionPresentFlag = 1;
            vui.colourPrimaries = signal.primaries;
            vui.transferCharacteristics = signal.transfer;
            vui.colourMatrix = signal.matrix;
            vui.timingInfoPresentFlag = 1;
            vui.numUnitInTicks = TIMING_TICKS;
            vui.timeScale = wanted.fps.max(1) * H264_TICKS_PER_FRAME;
            config.encodeCodecConfig.h264Config = codec;
        }
        Codec::Hevc => {
            let mut codec = hevc_of(&config);
            codec.idrPeriod = format::INFINITE_GOP;
            codec.sliceMode = SLICE_MODE_COUNT;
            codec.sliceModeData = SLICE_COUNT;
            codec.maxNumRefFramesInDPB = REFERENCE_FRAMES;
            codec.set_chromaFormatIDC(chroma_format_idc(wanted.chroma));
            codec.set_pixelBitDepthMinus8(0);
            codec.set_repeatSPSPPS(1);
            codec.set_enableLTR(0);
            codec.set_enableIntraRefresh(0);
            codec.set_outputAUD(0);
            let vui = &mut codec.hevcVUIParameters;
            vui.videoSignalTypePresentFlag = 1;
            vui.videoFormat = signal.video_format;
            vui.videoFullRangeFlag = 0;
            vui.colourDescriptionPresentFlag = 1;
            vui.colourPrimaries = signal.primaries;
            vui.transferCharacteristics = signal.transfer;
            vui.colourMatrix = signal.matrix;
            vui.timingInfoPresentFlag = 1;
            vui.numUnitInTicks = TIMING_TICKS;
            vui.timeScale = wanted.fps.max(1);
            config.encodeCodecConfig.hevcConfig = codec;
        }
    }
    config
}

pub(super) fn initialize_params(wanted: EncoderConfig, fps: u32) -> sys::NV_ENC_INITIALIZE_PARAMS {
    sys::NV_ENC_INITIALIZE_PARAMS {
        version: format::INITIALIZE_VERSION,
        encodeGUID: format::codec_guid(wanted.codec),
        presetGUID: format::PRESET_P4,
        encodeWidth: wanted.size.w,
        encodeHeight: wanted.size.h,
        darWidth: wanted.size.w,
        darHeight: wanted.size.h,
        frameRateNum: fps.max(1),
        frameRateDen: 1,
        enablePTD: 1,
        tuningInfo: sys::NV_ENC_TUNING_INFO_NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{Chroma, ColorSpace, Size};

    use super::*;

    fn wanted(codec: Codec, chroma: Chroma) -> EncoderConfig {
        EncoderConfig {
            codec,
            chroma,
            bit_depth: 8,
            size: Size::new(2560, 1440),
            fps: 60,
            bitrate: 30_000_000,
            color: ColorSpace::DisplayP3,
        }
    }

    fn tuned(codec: Codec, chroma: Chroma) -> sys::NV_ENC_CONFIG {
        tune(
            sys::NV_ENC_CONFIG::default(),
            wanted(codec, chroma),
            RateControl::new(30_000_000, 60),
        )
    }

    #[test]
    fn the_rate_control_is_variable_bitrate_capped_at_the_average_with_a_one_frame_buffer() {
        let config = tuned(Codec::Hevc, Chroma::Yuv420);
        assert_eq!(
            config.rcParams.rateControlMode,
            sys::_NV_ENC_PARAMS_RC_MODE_NV_ENC_PARAMS_RC_VBR
        );
        assert_eq!(config.rcParams.averageBitRate, 30_000_000);
        assert_eq!(config.rcParams.maxBitRate, 30_000_000);
        assert_eq!(config.rcParams.vbvBufferSize, 500_000);
        assert_eq!(config.rcParams.vbvInitialDelay, 500_000);
        assert_eq!(config.rcParams.lookaheadDepth, 0);
    }

    #[test]
    fn a_new_rate_changes_only_the_rate_fields() {
        let mut config = tuned(Codec::Hevc, Chroma::Yuv420);
        apply_rate(&mut config, RateControl::new(10_000_000, 30));
        assert_eq!(config.rcParams.averageBitRate, 10_000_000);
        assert_eq!(config.rcParams.vbvBufferSize, 333_333);
        assert_eq!(config.gopLength, format::INFINITE_GOP);
    }

    #[test]
    fn the_gop_is_infinite_without_b_frames() {
        for codec in [Codec::H264, Codec::Hevc] {
            let config = tuned(codec, Chroma::Yuv420);
            assert_eq!(config.gopLength, format::INFINITE_GOP);
            assert_eq!(config.frameIntervalP, 1);
            assert_eq!(config.version, format::CONFIG_VERSION);
        }
    }

    #[test]
    fn h264_gets_one_slice_repeated_headers_and_the_colour_description() {
        let config = tuned(Codec::H264, Chroma::Yuv420);
        let codec = h264_of(&config);
        assert_eq!(codec.idrPeriod, format::INFINITE_GOP);
        assert_eq!((codec.sliceMode, codec.sliceModeData), (3, 1));
        assert_eq!(codec.repeatSPSPPS(), 1);
        assert_eq!(codec.enableLTR(), 0);
        assert_eq!(codec.chromaFormatIDC, 1);
        let vui = codec.h264VUIParameters;
        assert_eq!((vui.videoSignalTypePresentFlag, vui.videoFullRangeFlag), (1, 0));
        assert_eq!(
            (vui.colourPrimaries, vui.transferCharacteristics, vui.colourMatrix),
            (12, 13, 1)
        );
        assert_eq!(vui.timeScale, 120);
    }

    #[test]
    fn hevc_four_four_four_asks_for_the_range_extensions_profile_and_chroma() {
        let config = tuned(Codec::Hevc, Chroma::Yuv444);
        assert_eq!(
            config.profileGUID,
            format::profile_guid(Codec::Hevc, Chroma::Yuv444)
        );
        let codec = hevc_of(&config);
        assert_eq!(codec.chromaFormatIDC(), 3);
        assert_eq!(codec.pixelBitDepthMinus8(), 0);
        assert_eq!(codec.repeatSPSPPS(), 1);
        assert_eq!((codec.sliceMode, codec.sliceModeData), (3, 1));
        assert_eq!(codec.hevcVUIParameters.timeScale, 60);
    }

    #[test]
    fn initialisation_names_the_codec_the_size_and_the_frame_rate() {
        let params = initialize_params(wanted(Codec::H264, Chroma::Yuv420), 30);
        assert_eq!(params.encodeGUID, format::H264_CODEC);
        assert_eq!((params.encodeWidth, params.encodeHeight), (2560, 1440));
        assert_eq!((params.frameRateNum, params.frameRateDen), (30, 1));
        assert_eq!(params.enablePTD, 1);
        assert_eq!(params.version, format::INITIALIZE_VERSION);
    }
}
