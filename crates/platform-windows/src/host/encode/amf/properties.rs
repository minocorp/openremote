use openremote_media::{Chroma, Codec, ColorSpace};

use super::abi::Variant;
use crate::host::encode::ltr::{FramePlan, LTR_SLOTS, Reference};

const USAGE_ULTRA_LOW_LATENCY: i64 = 1;
const PICTURE_TYPE_IDR: i64 = 2;
const LTR_MODE_KEEP_UNUSED: i64 = 1;
const COLOR_PROFILE_709: i64 = 1;
const TRANSFER_SRGB: i64 = 13;
const MATRIX_BT709: i64 = 1;
const PRIMARIES_BT709: i64 = 1;
const PRIMARIES_P3_D65: i64 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Property {
    pub(crate) name: &'static str,
    pub(crate) value: Variant,
}

impl Property {
    fn int(name: &'static str, value: i64) -> Self {
        Self {
            name,
            value: Variant::int(value),
        }
    }

    fn boolean(name: &'static str, value: bool) -> Self {
        Self {
            name,
            value: Variant::boolean(value),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Names {
    pub(crate) component: &'static str,
    usage: &'static str,
    profile: (&'static str, i64),
    rate_control: (&'static str, i64),
    no_b_frames: Option<&'static str>,
    header_insertion: Option<(&'static str, i64)>,
    gop: &'static str,
    slices: &'static str,
    max_ltr_frames: &'static str,
    ltr_mode: &'static str,
    low_latency: &'static str,
    enforce_hrd: &'static str,
    filler_data: &'static str,
    skip_frame: &'static str,
    target_bitrate: &'static str,
    peak_bitrate: &'static str,
    vbv_buffer_size: &'static str,
    frame_rate: &'static str,
    force_picture_type: &'static str,
    parameter_sets: &'static [&'static str],
    mark_ltr: &'static str,
    ltr_references: &'static str,
    output_color_profile: &'static str,
    output_transfer: &'static str,
    output_primaries: &'static str,
    output_matrix: &'static str,
    output_full_range: &'static str,
    input_transfer: &'static str,
    input_primaries: &'static str,
}

static H264: Names = Names {
    component: "AMFVideoEncoderVCE_AVC",
    usage: "Usage",
    profile: ("Profile", 100),
    rate_control: ("RateControlMethod", 2),
    no_b_frames: Some("BPicturesPattern"),
    header_insertion: None,
    gop: "IDRPeriod",
    slices: "SlicesPerFrame",
    max_ltr_frames: "MaxOfLTRFrames",
    ltr_mode: "LTRMode",
    low_latency: "LowLatencyInternal",
    enforce_hrd: "EnforceHRD",
    filler_data: "FillerDataEnable",
    skip_frame: "RateControlSkipFrameEnable",
    target_bitrate: "TargetBitrate",
    peak_bitrate: "PeakBitrate",
    vbv_buffer_size: "VBVBufferSize",
    frame_rate: "FrameRate",
    force_picture_type: "ForcePictureType",
    parameter_sets: &["InsertSPS", "InsertPPS"],
    mark_ltr: "MarkCurrentWithLTRIndex",
    ltr_references: "ForceLTRReferenceBitfield",
    output_color_profile: "OutColorProfile",
    output_transfer: "OutColorTransferChar",
    output_primaries: "OutColorPrimaries",
    output_matrix: "OutMatrixCoeff",
    output_full_range: "FullRangeColor",
    input_transfer: "InColorTransferChar",
    input_primaries: "InColorPrimaries",
};

static HEVC: Names = Names {
    component: "AMFVideoEncoderHW_HEVC",
    usage: "HevcUsage",
    profile: ("HevcProfile", 1),
    rate_control: ("HevcRateControlMethod", 2),
    no_b_frames: None,
    header_insertion: Some(("HevcHeaderInsertionMode", 2)),
    gop: "HevcGOPSize",
    slices: "HevcSlicesPerFrame",
    max_ltr_frames: "HevcMaxOfLTRFrames",
    ltr_mode: "HevcLTRMode",
    low_latency: "LowLatencyInternal",
    enforce_hrd: "HevcEnforceHRD",
    filler_data: "HevcFillerDataEnable",
    skip_frame: "HevcRateControlSkipFrameEnable",
    target_bitrate: "HevcTargetBitrate",
    peak_bitrate: "HevcPeakBitrate",
    vbv_buffer_size: "HevcVBVBufferSize",
    frame_rate: "HevcFrameRate",
    force_picture_type: "HevcForcePictureType",
    parameter_sets: &["HevcInsertHeader"],
    mark_ltr: "HevcMarkCurrentWithLTRIndex",
    ltr_references: "HevcForceLTRReferenceBitfield",
    output_color_profile: "HevcOutColorProfile",
    output_transfer: "HevcOutColorTransferChar",
    output_primaries: "HevcOutColorPrimaries",
    output_matrix: "HevcOutMatrixCoeff",
    output_full_range: "HevcNominalRange",
    input_transfer: "HevcInColorTransferChar",
    input_primaries: "HevcInColorPrimaries",
};

pub(crate) fn names(codec: Codec) -> &'static Names {
    match codec {
        Codec::H264 => &H264,
        Codec::Hevc => &HEVC,
    }
}

pub(crate) fn supports(chroma: Chroma, bit_depth: u8) -> bool {
    chroma == Chroma::Yuv420 && bit_depth == 8
}

pub(crate) fn session(names: &Names, ltr: bool) -> Vec<Property> {
    let mut properties = vec![
        Property::int(names.usage, USAGE_ULTRA_LOW_LATENCY),
        Property::int(names.profile.0, names.profile.1),
        Property::int(names.rate_control.0, names.rate_control.1),
        Property::int(names.gop, 0),
        Property::int(names.slices, 1),
    ];
    properties.extend(names.no_b_frames.map(|name| Property::int(name, 0)));
    if ltr {
        properties.extend(long_term(names));
    }
    properties
}

pub(crate) fn long_term(names: &Names) -> [Property; 2] {
    [
        Property::int(names.max_ltr_frames, i64::try_from(LTR_SLOTS).unwrap_or(i64::MAX)),
        Property::int(names.ltr_mode, LTR_MODE_KEEP_UNUSED),
    ]
}

pub(crate) fn tuning(names: &Names) -> Vec<Property> {
    let mut properties = vec![
        Property::boolean(names.low_latency, true),
        Property::boolean(names.enforce_hrd, true),
        Property::boolean(names.filler_data, false),
        Property::boolean(names.skip_frame, false),
    ];
    properties.extend(
        names
            .header_insertion
            .map(|(name, mode)| Property::int(name, mode)),
    );
    properties
}

pub(crate) fn rate(names: &Names, bitrate: u32, fps: u32) -> [Property; 4] {
    let fps = fps.max(1);
    [
        Property::int(names.target_bitrate, i64::from(bitrate)),
        Property::int(names.peak_bitrate, i64::from(bitrate)),
        Property::int(names.vbv_buffer_size, i64::from(bitrate / fps)),
        Property {
            name: names.frame_rate,
            value: Variant::rate(fps, 1),
        },
    ]
}

pub(crate) fn color(names: &Names, color: ColorSpace) -> [Property; 7] {
    let primaries = match color {
        ColorSpace::Srgb => PRIMARIES_BT709,
        ColorSpace::DisplayP3 => PRIMARIES_P3_D65,
    };
    [
        Property::int(names.output_color_profile, COLOR_PROFILE_709),
        Property::int(names.output_transfer, TRANSFER_SRGB),
        Property::int(names.output_primaries, primaries),
        Property::int(names.output_matrix, MATRIX_BT709),
        Property::boolean(names.output_full_range, false),
        Property::int(names.input_transfer, TRANSFER_SRGB),
        Property::int(names.input_primaries, primaries),
    ]
}

pub(crate) fn frame(names: &Names, plan: FramePlan) -> Vec<Property> {
    let mut properties = Vec::new();
    if plan.keyframe {
        properties.push(Property::int(names.force_picture_type, PICTURE_TYPE_IDR));
        properties.extend(
            names
                .parameter_sets
                .iter()
                .map(|&name| Property::boolean(name, true)),
        );
    }
    if let Some(slot) = plan.mark {
        properties.push(Property::int(names.mark_ltr, i64::from(slot)));
    }
    if let Reference::LongTerm(slot) = plan.reference {
        properties.push(Property::int(names.ltr_references, 1_i64 << slot));
    }
    properties
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREVIOUS: FramePlan = FramePlan {
        keyframe: false,
        reference: Reference::Previous,
        mark: None,
    };

    fn value(properties: &[Property], name: &str) -> Option<Variant> {
        properties
            .iter()
            .find(|property| property.name == name)
            .map(|property| property.value)
    }

    #[test]
    fn only_8_bit_4_2_0_is_encoded_with_amf() {
        let cases = [
            (Chroma::Yuv420, 8, true),
            (Chroma::Yuv420, 10, false),
            (Chroma::Yuv422, 8, false),
            (Chroma::Yuv444, 8, false),
        ];
        for (chroma, bit_depth, expected) in cases {
            assert_eq!(supports(chroma, bit_depth), expected, "{chroma:?} {bit_depth}");
        }
    }

    #[test]
    fn each_codec_opens_its_own_amf_component() {
        assert_eq!(names(Codec::H264).component, "AMFVideoEncoderVCE_AVC");
        assert_eq!(names(Codec::Hevc).component, "AMFVideoEncoderHW_HEVC");
    }

    #[test]
    fn usage_comes_first_because_it_resets_every_other_property() {
        for (codec, usage) in [(Codec::H264, "Usage"), (Codec::Hevc, "HevcUsage")] {
            let properties = session(names(codec), true);
            assert_eq!(
                properties[0],
                Property::int(usage, USAGE_ULTRA_LOW_LATENCY),
                "{codec:?}"
            );
        }
    }

    #[test]
    fn the_session_has_an_infinite_gop_one_slice_and_no_b_frames() {
        let cases = [
            (
                Codec::H264,
                "IDRPeriod",
                "SlicesPerFrame",
                Some("BPicturesPattern"),
            ),
            (Codec::Hevc, "HevcGOPSize", "HevcSlicesPerFrame", None),
        ];
        for (codec, gop, slices, b_frames) in cases {
            let properties = session(names(codec), false);
            assert_eq!(value(&properties, gop), Some(Variant::int(0)), "{codec:?}");
            assert_eq!(value(&properties, slices), Some(Variant::int(1)), "{codec:?}");
            if let Some(b_frames) = b_frames {
                assert_eq!(value(&properties, b_frames), Some(Variant::int(0)), "{codec:?}");
            }
        }
    }

    #[test]
    fn rate_control_is_peak_constrained_vbr_with_main_or_high_profile() {
        let cases = [
            (Codec::H264, "RateControlMethod", "Profile", 100),
            (Codec::Hevc, "HevcRateControlMethod", "HevcProfile", 1),
        ];
        for (codec, method, profile, expected_profile) in cases {
            let properties = session(names(codec), false);
            assert_eq!(value(&properties, method), Some(Variant::int(2)), "{codec:?}");
            assert_eq!(
                value(&properties, profile),
                Some(Variant::int(expected_profile)),
                "{codec:?}"
            );
        }
    }

    #[test]
    fn two_user_controlled_ltr_slots_are_reserved_only_when_ltr_is_on() {
        let cases = [
            (Codec::H264, "MaxOfLTRFrames", "LTRMode"),
            (Codec::Hevc, "HevcMaxOfLTRFrames", "HevcLTRMode"),
        ];
        for (codec, max, mode) in cases {
            let with = session(names(codec), true);
            assert_eq!(value(&with, max), Some(Variant::int(2)), "{codec:?}");
            assert_eq!(
                value(&with, mode),
                Some(Variant::int(LTR_MODE_KEEP_UNUSED)),
                "{codec:?}"
            );
            let without = session(names(codec), false);
            assert_eq!(value(&without, max), None, "{codec:?}");
            assert_eq!(value(&without, mode), None, "{codec:?}");
        }
    }

    #[test]
    fn tuning_keeps_latency_low_and_every_frame_coded() {
        let cases = [
            (Codec::H264, "EnforceHRD", "RateControlSkipFrameEnable", None),
            (
                Codec::Hevc,
                "HevcEnforceHRD",
                "HevcRateControlSkipFrameEnable",
                Some("HevcHeaderInsertionMode"),
            ),
        ];
        for (codec, hrd, skip, insertion) in cases {
            let properties = tuning(names(codec));
            assert_eq!(
                value(&properties, "LowLatencyInternal"),
                Some(Variant::boolean(true)),
                "{codec:?}"
            );
            assert_eq!(value(&properties, hrd), Some(Variant::boolean(true)), "{codec:?}");
            assert_eq!(
                value(&properties, skip),
                Some(Variant::boolean(false)),
                "{codec:?}"
            );
            if let Some(insertion) = insertion {
                assert_eq!(value(&properties, insertion), Some(Variant::int(2)), "{codec:?}");
            }
        }
    }

    #[test]
    fn the_bitrate_is_both_target_and_peak_and_the_vbv_holds_one_frame() {
        let cases = [
            (20_000_000, 60, 333_333),
            (8_000_000, 30, 266_666),
            (1_000_000, 0, 1_000_000),
        ];
        for (bitrate, fps, vbv) in cases {
            let properties = rate(names(Codec::Hevc), bitrate, fps);
            let expected = i64::from(bitrate);
            assert_eq!(
                value(&properties, "HevcTargetBitrate"),
                Some(Variant::int(expected))
            );
            assert_eq!(
                value(&properties, "HevcPeakBitrate"),
                Some(Variant::int(expected))
            );
            assert_eq!(
                value(&properties, "HevcVBVBufferSize"),
                Some(Variant::int(vbv)),
                "{fps}"
            );
            assert_eq!(
                value(&properties, "HevcFrameRate"),
                Some(Variant::rate(fps.max(1), 1)),
                "{fps}"
            );
        }
    }

    #[test]
    fn the_vui_says_limited_range_bt709_matrix_srgb_transfer_and_the_source_primaries() {
        let cases = [
            (ColorSpace::Srgb, PRIMARIES_BT709),
            (ColorSpace::DisplayP3, PRIMARIES_P3_D65),
        ];
        for (space, primaries) in cases {
            let properties = color(names(Codec::H264), space);
            assert_eq!(
                value(&properties, "OutColorPrimaries"),
                Some(Variant::int(primaries))
            );
            assert_eq!(
                value(&properties, "InColorPrimaries"),
                Some(Variant::int(primaries))
            );
            assert_eq!(value(&properties, "OutColorTransferChar"), Some(Variant::int(13)));
            assert_eq!(value(&properties, "OutMatrixCoeff"), Some(Variant::int(1)));
            assert_eq!(value(&properties, "OutColorProfile"), Some(Variant::int(1)));
            assert_eq!(
                value(&properties, "FullRangeColor"),
                Some(Variant::boolean(false))
            );
        }
    }

    #[test]
    fn a_keyframe_forces_an_idr_carrying_its_parameter_sets() {
        let keyframe = FramePlan {
            keyframe: true,
            ..PREVIOUS
        };
        assert_eq!(
            frame(names(Codec::H264), keyframe),
            vec![
                Property::int("ForcePictureType", 2),
                Property::boolean("InsertSPS", true),
                Property::boolean("InsertPPS", true),
            ]
        );
        assert_eq!(
            frame(names(Codec::Hevc), keyframe),
            vec![
                Property::int("HevcForcePictureType", 2),
                Property::boolean("HevcInsertHeader", true),
            ]
        );
    }

    #[test]
    fn long_term_plans_mark_a_slot_or_reference_it_through_a_bitfield() {
        let cases = [
            (PREVIOUS, vec![]),
            (
                FramePlan {
                    mark: Some(1),
                    ..PREVIOUS
                },
                vec![Property::int("HevcMarkCurrentWithLTRIndex", 1)],
            ),
            (
                FramePlan {
                    reference: Reference::LongTerm(0),
                    ..PREVIOUS
                },
                vec![Property::int("HevcForceLTRReferenceBitfield", 0b01)],
            ),
            (
                FramePlan {
                    reference: Reference::LongTerm(1),
                    ..PREVIOUS
                },
                vec![Property::int("HevcForceLTRReferenceBitfield", 0b10)],
            ),
            (
                FramePlan {
                    keyframe: true,
                    reference: Reference::Previous,
                    mark: Some(0),
                },
                vec![
                    Property::int("HevcForcePictureType", 2),
                    Property::boolean("HevcInsertHeader", true),
                    Property::int("HevcMarkCurrentWithLTRIndex", 0),
                ],
            ),
        ];
        for (plan, expected) in cases {
            assert_eq!(frame(names(Codec::Hevc), plan), expected, "{plan:?}");
        }
    }

    #[test]
    fn hevc_property_names_carry_the_hevc_prefix_except_the_shared_low_latency_switch() {
        let properties = [
            session(&HEVC, true),
            tuning(&HEVC),
            rate(&HEVC, 1, 1).to_vec(),
            color(&HEVC, ColorSpace::Srgb).to_vec(),
            frame(
                &HEVC,
                FramePlan {
                    keyframe: true,
                    reference: Reference::LongTerm(0),
                    mark: Some(0),
                },
            ),
        ]
        .concat();
        for property in properties {
            assert!(
                property.name.starts_with("Hevc") || property.name == "LowLatencyInternal",
                "{}",
                property.name
            );
        }
    }
}
