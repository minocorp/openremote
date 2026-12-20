use openremote_media::bitstream::HevcTools;

pub(crate) const HEVC_SUPPORT_SAO: i32 = 0x8;
pub(crate) const HEVC_SUPPORT_AMP: i32 = 0x10;
pub(crate) const HEVC_REQUIRES_AMP: i32 = 0x20;
pub(crate) const HEVC_SUPPORT_TRANSFORM_SKIP: i32 = 0x40;
pub(crate) const HEVC_REQUIRES_TRANSFORM_SKIP_ROTATION: i32 = 0x800;
pub(crate) const HEVC_REQUIRES_TRANSFORM_SKIP_CONTEXT: i32 = 0x2000;
pub(crate) const HEVC_REQUIRES_IMPLICIT_RDPCM: i32 = 0x8000;
pub(crate) const HEVC_REQUIRES_EXPLICIT_RDPCM: i32 = 0x2_0000;
pub(crate) const HEVC_REQUIRES_EXTENDED_PRECISION: i32 = 0x8_0000;
pub(crate) const HEVC_REQUIRES_INTRA_SMOOTHING_DISABLED: i32 = 0x20_0000;
pub(crate) const HEVC_REQUIRES_HIGH_PRECISION_OFFSETS: i32 = 0x80_0000;
pub(crate) const HEVC_REQUIRES_PERSISTENT_RICE_ADAPTATION: i32 = 0x200_0000;
pub(crate) const HEVC_REQUIRES_CABAC_BYPASS_ALIGNMENT: i32 = 0x800_0000;
pub(crate) const HEVC_REQUIRES_CROSS_COMPONENT_PREDICTION: i32 = 0x2000_0000;
pub(crate) const HEVC_REQUIRES_CHROMA_QP_OFFSET_LIST: i32 = i32::MIN;
pub(crate) const HEVC_REQUIRES_SEPARATE_COLOUR_PLANE: i32 = 0x2;

pub(crate) const HEVC_CONFIG_SAO: i32 = 0x4;
pub(crate) const HEVC_CONFIG_LONG_TERM: i32 = 0x8;
pub(crate) const HEVC_CONFIG_AMP: i32 = 0x10;
pub(crate) const HEVC_CONFIG_TRANSFORM_SKIP: i32 = 0x20;
pub(crate) const HEVC_CONFIG_TRANSFORM_SKIP_ROTATION: i32 = 0x80;
pub(crate) const HEVC_CONFIG_TRANSFORM_SKIP_CONTEXT: i32 = 0x100;
pub(crate) const HEVC_CONFIG_IMPLICIT_RDPCM: i32 = 0x200;
pub(crate) const HEVC_CONFIG_EXPLICIT_RDPCM: i32 = 0x400;
pub(crate) const HEVC_CONFIG_EXTENDED_PRECISION: i32 = 0x800;
pub(crate) const HEVC_CONFIG_INTRA_SMOOTHING_DISABLED: i32 = 0x1000;
pub(crate) const HEVC_CONFIG_HIGH_PRECISION_OFFSETS: i32 = 0x2000;
pub(crate) const HEVC_CONFIG_PERSISTENT_RICE_ADAPTATION: i32 = 0x4000;
pub(crate) const HEVC_CONFIG_CABAC_BYPASS_ALIGNMENT: i32 = 0x8000;

pub(crate) const H264_SUPPORT_CABAC: i32 = 0x1;
pub(crate) const H264_SUPPORT_TRANSFORM_8X8: i32 = 0x8;
pub(crate) const H264_DEBLOCK_ALL_EDGES: i32 = 0x1;
pub(crate) const H264_CONFIG_TRANSFORM_8X8: i32 = 0x2;
pub(crate) const H264_CONFIG_CABAC: i32 = 0x4;

const HEVC_REQUIRED: [(i32, HevcTools); 10] = [
    (HEVC_REQUIRES_AMP, HevcTools::AMP),
    (
        HEVC_REQUIRES_TRANSFORM_SKIP_ROTATION,
        HevcTools::TRANSFORM_SKIP_ROTATION,
    ),
    (
        HEVC_REQUIRES_TRANSFORM_SKIP_CONTEXT,
        HevcTools::TRANSFORM_SKIP_CONTEXT,
    ),
    (HEVC_REQUIRES_IMPLICIT_RDPCM, HevcTools::IMPLICIT_RDPCM),
    (HEVC_REQUIRES_EXPLICIT_RDPCM, HevcTools::EXPLICIT_RDPCM),
    (HEVC_REQUIRES_EXTENDED_PRECISION, HevcTools::EXTENDED_PRECISION),
    (
        HEVC_REQUIRES_INTRA_SMOOTHING_DISABLED,
        HevcTools::INTRA_SMOOTHING_DISABLED,
    ),
    (
        HEVC_REQUIRES_HIGH_PRECISION_OFFSETS,
        HevcTools::HIGH_PRECISION_OFFSETS,
    ),
    (
        HEVC_REQUIRES_PERSISTENT_RICE_ADAPTATION,
        HevcTools::PERSISTENT_RICE_ADAPTATION,
    ),
    (
        HEVC_REQUIRES_CABAC_BYPASS_ALIGNMENT,
        HevcTools::CABAC_BYPASS_ALIGNMENT,
    ),
];

const HEVC_UNWRITTEN: i32 = HEVC_REQUIRES_CROSS_COMPONENT_PREDICTION | HEVC_REQUIRES_CHROMA_QP_OFFSET_LIST;

const HEVC_CONFIGURATION: [(HevcTools, i32); 13] = [
    (HevcTools::AMP, HEVC_CONFIG_AMP),
    (HevcTools::SAO, HEVC_CONFIG_SAO),
    (HevcTools::TRANSFORM_SKIP, HEVC_CONFIG_TRANSFORM_SKIP),
    (HevcTools::LONG_TERM, HEVC_CONFIG_LONG_TERM),
    (
        HevcTools::TRANSFORM_SKIP_ROTATION,
        HEVC_CONFIG_TRANSFORM_SKIP_ROTATION,
    ),
    (
        HevcTools::TRANSFORM_SKIP_CONTEXT,
        HEVC_CONFIG_TRANSFORM_SKIP_CONTEXT,
    ),
    (HevcTools::IMPLICIT_RDPCM, HEVC_CONFIG_IMPLICIT_RDPCM),
    (HevcTools::EXPLICIT_RDPCM, HEVC_CONFIG_EXPLICIT_RDPCM),
    (HevcTools::EXTENDED_PRECISION, HEVC_CONFIG_EXTENDED_PRECISION),
    (
        HevcTools::INTRA_SMOOTHING_DISABLED,
        HEVC_CONFIG_INTRA_SMOOTHING_DISABLED,
    ),
    (
        HevcTools::HIGH_PRECISION_OFFSETS,
        HEVC_CONFIG_HIGH_PRECISION_OFFSETS,
    ),
    (
        HevcTools::PERSISTENT_RICE_ADAPTATION,
        HEVC_CONFIG_PERSISTENT_RICE_ADAPTATION,
    ),
    (
        HevcTools::CABAC_BYPASS_ALIGNMENT,
        HEVC_CONFIG_CABAC_BYPASS_ALIGNMENT,
    ),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HevcSupport {
    pub(crate) flags: i32,
    pub(crate) flags1: i32,
    pub(crate) transform_skip_sizes: u32,
    pub(crate) sao_luma_scales: u32,
    pub(crate) sao_chroma_scales: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct H264Tools {
    pub(crate) cabac: bool,
    pub(crate) transform_8x8: bool,
}

pub(crate) fn hevc_tools(support: HevcSupport, range_extensions: bool, long_term: bool) -> Option<HevcTools> {
    if support.flags & HEVC_UNWRITTEN != 0 || support.flags1 & HEVC_REQUIRES_SEPARATE_COLOUR_PLANE != 0 {
        return None;
    }
    let default_allowed = |values: u32| !range_extensions || values & 1 != 0;
    let optional = [
        (HEVC_SUPPORT_AMP, true, HevcTools::AMP),
        (
            HEVC_SUPPORT_SAO,
            default_allowed(support.sao_luma_scales) && default_allowed(support.sao_chroma_scales),
            HevcTools::SAO,
        ),
        (
            HEVC_SUPPORT_TRANSFORM_SKIP,
            default_allowed(support.transform_skip_sizes),
            HevcTools::TRANSFORM_SKIP,
        ),
    ];
    let chosen = optional
        .into_iter()
        .filter(|(flag, allowed, _)| support.flags & flag != 0 && *allowed)
        .map(|(_, _, tool)| tool)
        .chain(
            HEVC_REQUIRED
                .into_iter()
                .filter(|(flag, _)| support.flags & flag != 0)
                .map(|(_, tool)| tool),
        )
        .chain(long_term.then_some(HevcTools::LONG_TERM))
        .fold(HevcTools::default(), |tools, tool| tools | tool);
    Some(chosen)
}

pub(crate) fn hevc_configuration_flags(tools: HevcTools) -> i32 {
    HEVC_CONFIGURATION
        .into_iter()
        .filter(|(tool, _)| tools.contains(*tool))
        .fold(0, |flags, (_, flag)| flags | flag)
}

pub(crate) const fn h264_tools(flags: i32, deblocking_modes: i32) -> Option<H264Tools> {
    if deblocking_modes & H264_DEBLOCK_ALL_EDGES == 0 {
        return None;
    }
    Some(H264Tools {
        cabac: flags & H264_SUPPORT_CABAC != 0,
        transform_8x8: flags & H264_SUPPORT_TRANSFORM_8X8 != 0,
    })
}

pub(crate) const fn h264_configuration_flags(tools: H264Tools) -> i32 {
    let cabac = if tools.cabac { H264_CONFIG_CABAC } else { 0 };
    let transform = if tools.transform_8x8 {
        H264_CONFIG_TRANSFORM_8X8
    } else {
        0
    };
    cabac | transform
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERYTHING_OPTIONAL: i32 = HEVC_SUPPORT_SAO | HEVC_SUPPORT_AMP | HEVC_SUPPORT_TRANSFORM_SKIP;

    #[test]
    fn optional_hevc_tools_are_enabled_when_the_driver_supports_them() {
        let support = HevcSupport {
            flags: EVERYTHING_OPTIONAL,
            ..HevcSupport::default()
        };
        let tools = hevc_tools(support, false, false).unwrap();
        assert_eq!(tools, HevcTools::AMP | HevcTools::SAO | HevcTools::TRANSFORM_SKIP);
        assert_eq!(
            hevc_configuration_flags(tools),
            HEVC_CONFIG_AMP | HEVC_CONFIG_SAO | HEVC_CONFIG_TRANSFORM_SKIP
        );
    }

    #[test]
    fn long_term_references_follow_the_request() {
        let with = hevc_tools(HevcSupport::default(), false, true).unwrap();
        let without = hevc_tools(HevcSupport::default(), false, false).unwrap();
        assert_eq!(hevc_configuration_flags(with), HEVC_CONFIG_LONG_TERM);
        assert_eq!(hevc_configuration_flags(without), 0);
    }

    #[test]
    fn required_range_extension_tools_are_always_enabled() {
        let cases = [
            (HEVC_REQUIRES_AMP, HevcTools::AMP, HEVC_CONFIG_AMP),
            (
                HEVC_REQUIRES_IMPLICIT_RDPCM,
                HevcTools::IMPLICIT_RDPCM,
                HEVC_CONFIG_IMPLICIT_RDPCM,
            ),
            (
                HEVC_REQUIRES_CABAC_BYPASS_ALIGNMENT,
                HevcTools::CABAC_BYPASS_ALIGNMENT,
                HEVC_CONFIG_CABAC_BYPASS_ALIGNMENT,
            ),
            (
                HEVC_REQUIRES_PERSISTENT_RICE_ADAPTATION,
                HevcTools::PERSISTENT_RICE_ADAPTATION,
                HEVC_CONFIG_PERSISTENT_RICE_ADAPTATION,
            ),
        ];
        for (required, tool, flag) in cases {
            let support = HevcSupport {
                flags: required,
                ..HevcSupport::default()
            };
            let tools = hevc_tools(support, true, false).unwrap();
            assert_eq!(tools, tool, "{required:#x}");
            assert_eq!(hevc_configuration_flags(tools), flag);
        }
    }

    #[test]
    fn a_layout_that_needs_syntax_the_headers_do_not_write_is_refused() {
        for (flags, flags1) in [
            (HEVC_REQUIRES_CROSS_COMPONENT_PREDICTION, 0),
            (HEVC_REQUIRES_CHROMA_QP_OFFSET_LIST, 0),
            (0, HEVC_REQUIRES_SEPARATE_COLOUR_PLANE),
        ] {
            let support = HevcSupport {
                flags,
                flags1,
                ..HevcSupport::default()
            };
            assert_eq!(hevc_tools(support, true, false), None, "{flags:#x} {flags1:#x}");
        }
    }

    #[test]
    fn four_four_four_drops_tools_whose_default_parameters_are_not_allowed() {
        let support = HevcSupport {
            flags: EVERYTHING_OPTIONAL,
            transform_skip_sizes: 0b10,
            sao_luma_scales: 0b1,
            sao_chroma_scales: 0b1,
            ..HevcSupport::default()
        };
        assert_eq!(
            hevc_tools(support, true, false),
            Some(HevcTools::AMP | HevcTools::SAO)
        );
        assert_eq!(
            hevc_tools(support, false, false),
            Some(HevcTools::AMP | HevcTools::SAO | HevcTools::TRANSFORM_SKIP)
        );
    }

    #[test]
    fn h264_uses_cabac_and_eight_by_eight_transforms_when_available() {
        let cases = [
            (
                H264_SUPPORT_CABAC | H264_SUPPORT_TRANSFORM_8X8,
                H264_DEBLOCK_ALL_EDGES,
                Some((true, true)),
                6,
            ),
            (
                H264_SUPPORT_CABAC,
                H264_DEBLOCK_ALL_EDGES | 0x2,
                Some((true, false)),
                4,
            ),
            (0, H264_DEBLOCK_ALL_EDGES, Some((false, false)), 0),
            (H264_SUPPORT_CABAC, 0x2, None, 0),
        ];
        for (flags, deblocking, expected, configuration) in cases {
            let tools = h264_tools(flags, deblocking);
            assert_eq!(
                tools.map(|tools| (tools.cabac, tools.transform_8x8)),
                expected,
                "{flags:#x}"
            );
            if let Some(tools) = tools {
                assert_eq!(h264_configuration_flags(tools), configuration);
            }
        }
    }
}
