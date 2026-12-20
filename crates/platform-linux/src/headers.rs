use openremote_media::{
    Chroma, Codec, ColorSpace, Size,
    bitstream::{
        self, Crop, H264Coding, HevcCoding, HevcLayout, Sequence, crop, h264_parameter_sets,
        hevc_parameter_sets,
    },
};

const ALIGNMENT: u32 = 16;
const REFERENCES: u8 = 1;
const LOG2_MAX_POC_LSB: u8 = 12;
pub(crate) const LOG2_MAX_FRAME_NUM: u8 = 8;

const HEVC_LEVELS: [(u8, u64, u64); 10] = [
    (90, 552_960, 16_588_800),
    (93, 983_040, 33_177_600),
    (120, 2_228_224, 66_846_720),
    (123, 2_228_224, 133_693_440),
    (150, 8_912_896, 267_386_880),
    (153, 8_912_896, 534_773_760),
    (156, 8_912_896, 1_069_547_520),
    (180, 35_651_584, 1_069_547_520),
    (183, 35_651_584, 2_139_095_040),
    (186, 35_651_584, 4_278_190_080),
];

const H264_LEVELS: [(u8, u64, u64); 11] = [
    (31, 3_600, 108_000),
    (32, 5_120, 216_000),
    (40, 8_192, 245_760),
    (41, 8_192, 245_760),
    (42, 8_704, 522_240),
    (50, 22_080, 589_824),
    (51, 36_864, 983_040),
    (52, 36_864, 2_073_600),
    (60, 139_264, 4_177_920),
    (61, 139_264, 8_355_840),
    (62, 139_264, 16_711_680),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Coding {
    pub(crate) codec: Codec,
    pub(crate) chroma: Chroma,
    pub(crate) size: Size,
    pub(crate) fps: u32,
    pub(crate) color: ColorSpace,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HevcTools {
    pub(crate) log2_min_cb: u32,
    pub(crate) log2_ctb: u32,
    pub(crate) log2_min_tb: u32,
    pub(crate) log2_max_tb: u32,
    pub(crate) max_transform_depth_inter: u32,
    pub(crate) max_transform_depth_intra: u32,
    pub(crate) amp: bool,
    pub(crate) sao: bool,
    pub(crate) transform_skip: bool,
    pub(crate) cu_qp_delta: bool,
}

impl Default for HevcTools {
    fn default() -> Self {
        Self {
            log2_min_cb: 3,
            log2_ctb: 5,
            log2_min_tb: 2,
            log2_max_tb: 5,
            max_transform_depth_inter: 2,
            max_transform_depth_intra: 2,
            amp: false,
            sao: false,
            transform_skip: true,
            cu_qp_delta: true,
        }
    }
}

impl HevcTools {
    fn layout(self) -> HevcLayout {
        HevcLayout {
            min_cu_log2: narrow(self.log2_min_cb),
            max_cu_log2: narrow(self.log2_ctb),
            min_tu_log2: narrow(self.log2_min_tb),
            max_tu_log2: narrow(self.log2_max_tb),
            depth_inter: narrow(self.max_transform_depth_inter),
            depth_intra: narrow(self.max_transform_depth_intra),
        }
    }

    fn enabled(self) -> bitstream::HevcTools {
        [
            (self.amp, bitstream::HevcTools::AMP),
            (self.sao, bitstream::HevcTools::SAO),
            (self.transform_skip, bitstream::HevcTools::TRANSFORM_SKIP),
            (self.cu_qp_delta, bitstream::HevcTools::CU_QP_DELTA),
        ]
        .into_iter()
        .filter(|&(on, _)| on)
        .fold(bitstream::HevcTools::default(), |enabled, (_, tool)| {
            enabled | tool
        })
    }
}

impl Coding {
    pub(crate) const fn coded_size(self) -> Size {
        Size::new(
            self.size.w.next_multiple_of(ALIGNMENT),
            self.size.h.next_multiple_of(ALIGNMENT),
        )
    }

    pub(crate) fn crop(self) -> Option<Crop> {
        crop(self.chroma, self.size, self.coded_size())
    }

    fn luma_rate(self) -> (u64, u64) {
        let size = self.coded_size();
        let picture = u64::from(size.w) * u64::from(size.h);
        (picture, picture * u64::from(self.fps.max(1)))
    }

    fn sequence(self, level_idc: u8) -> Sequence {
        Sequence {
            size: self.size,
            chroma: self.chroma,
            level_idc,
            references: REFERENCES,
            color: self.color,
        }
    }

    fn hevc(self, tools: HevcTools) -> HevcCoding {
        HevcCoding {
            coded: self.coded_size(),
            high_tier: false,
            layout: tools.layout(),
            tools: tools.enabled(),
            log2_max_poc_lsb: LOG2_MAX_POC_LSB,
        }
    }

    const fn h264(self) -> H264Coding {
        H264Coding {
            coded: self.coded_size(),
            cabac: true,
            transform_8x8: true,
            log2_max_frame_num: LOG2_MAX_FRAME_NUM,
        }
    }
}

pub(crate) fn hevc_level_idc(coding: Coding) -> u8 {
    let (picture, rate) = coding.luma_rate();
    HEVC_LEVELS
        .iter()
        .find(|&&(_, max_picture, max_rate)| picture <= max_picture && rate <= max_rate)
        .map_or(186, |&(idc, _, _)| idc)
}

pub(crate) fn h264_level_idc(coding: Coding) -> u8 {
    let (picture, rate) = coding.luma_rate();
    let (macroblocks, macroblock_rate) = (picture / 256, rate / 256);
    H264_LEVELS
        .iter()
        .find(|&&(_, max_frame, max_rate)| macroblocks <= max_frame && macroblock_rate <= max_rate)
        .map_or(62, |&(idc, _, _)| idc)
}

pub(crate) fn parameter_sets(coding: Coding, tools: HevcTools) -> Vec<u8> {
    match coding.codec {
        Codec::Hevc => hevc_parameter_sets(&coding.sequence(hevc_level_idc(coding)), &coding.hevc(tools)),
        Codec::H264 => h264_parameter_sets(&coding.sequence(h264_level_idc(coding)), &coding.h264()),
    }
}

fn narrow(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use openremote_media::bitstream::{NalKind, SpsFormat, nal_units};

    use super::*;

    fn coding(codec: Codec, chroma: Chroma, w: u32, h: u32, fps: u32) -> Coding {
        Coding {
            codec,
            chroma,
            size: Size::new(w, h),
            fps,
            color: ColorSpace::Srgb,
        }
    }

    #[test]
    fn written_parameter_sets_read_back_as_the_requested_format() {
        for codec in [Codec::Hevc, Codec::H264] {
            for chroma in [Chroma::Yuv420, Chroma::Yuv444] {
                let stream = parameter_sets(coding(codec, chroma, 1920, 1080, 60), HevcTools::default());
                assert_eq!(
                    SpsFormat::find_in_annexb(codec, &stream),
                    Some(SpsFormat { chroma, bit_depth: 8 }),
                    "{codec:?} {chroma:?}"
                );
            }
        }
    }

    #[test]
    fn hevc_writes_vps_sps_and_pps_and_h264_writes_sps_and_pps() {
        let cases = [
            (Codec::Hevc, vec![NalKind::Vps, NalKind::Sps, NalKind::Pps]),
            (Codec::H264, vec![NalKind::Sps, NalKind::Pps]),
        ];
        for (codec, kinds) in cases {
            let stream = parameter_sets(coding(codec, Chroma::Yuv420, 1280, 720, 30), HevcTools::default());
            let written: Vec<NalKind> = nal_units(&stream).map(|nal| NalKind::of(codec, nal)).collect();
            assert_eq!(written, kinds, "{codec:?}");
        }
    }

    #[test]
    fn sizes_are_coded_in_whole_blocks_and_cropped_back() {
        let full_hd = coding(Codec::H264, Chroma::Yuv420, 1920, 1080, 60);
        assert_eq!(full_hd.coded_size(), Size::new(1920, 1088));
        assert_eq!(full_hd.crop(), Some(Crop { right: 0, bottom: 4 }));
        let odd_444 = coding(Codec::Hevc, Chroma::Yuv444, 1366, 768, 60);
        assert_eq!(odd_444.coded_size(), Size::new(1376, 768));
        assert_eq!(odd_444.crop(), Some(Crop { right: 10, bottom: 0 }));
        assert_eq!(coding(Codec::Hevc, Chroma::Yuv420, 2560, 1440, 60).crop(), None);
    }

    #[test]
    fn levels_grow_with_picture_size_and_rate() {
        let cases = [
            (1280, 720, 30, 93, 31),
            (1920, 1080, 30, 120, 40),
            (1920, 1080, 60, 123, 42),
            (2560, 1440, 60, 150, 51),
            (3840, 2160, 60, 153, 52),
            (5120, 2880, 60, 180, 60),
            (7680, 4320, 60, 183, 61),
        ];
        for (w, h, fps, hevc, h264) in cases {
            let size = coding(Codec::Hevc, Chroma::Yuv420, w, h, fps);
            assert_eq!(hevc_level_idc(size), hevc, "{w}x{h}@{fps}");
            assert_eq!(h264_level_idc(size), h264, "{w}x{h}@{fps}");
        }
    }

    #[test]
    fn sequences_signal_one_reference_at_the_chosen_level() {
        let sequence = coding(Codec::Hevc, Chroma::Yuv444, 1920, 1080, 60).sequence(123);
        assert_eq!(sequence.references, 1);
        assert_eq!(sequence.level_idc, 123);
        assert_eq!(sequence.size, Size::new(1920, 1080));
    }

    #[test]
    fn hevc_tools_map_onto_the_layout_and_the_enabled_tool_set() {
        let cases = [
            (
                HevcTools::default(),
                bitstream::HevcTools::TRANSFORM_SKIP | bitstream::HevcTools::CU_QP_DELTA,
            ),
            (
                HevcTools {
                    amp: true,
                    sao: true,
                    transform_skip: false,
                    cu_qp_delta: false,
                    ..HevcTools::default()
                },
                bitstream::HevcTools::AMP | bitstream::HevcTools::SAO,
            ),
        ];
        for (tools, enabled) in cases {
            let hevc = coding(Codec::Hevc, Chroma::Yuv420, 1366, 768, 60).hevc(tools);
            assert_eq!(hevc.tools, enabled, "{tools:?}");
            assert_eq!(hevc.coded, Size::new(1376, 768));
            assert!(!hevc.high_tier);
            assert_eq!(hevc.log2_max_poc_lsb, 12);
        }
        let layout = HevcTools {
            log2_min_cb: 4,
            log2_ctb: 6,
            log2_min_tb: 3,
            log2_max_tb: 5,
            max_transform_depth_inter: 3,
            max_transform_depth_intra: 1,
            ..HevcTools::default()
        }
        .layout();
        assert_eq!(
            [
                layout.min_cu_log2,
                layout.max_cu_log2,
                layout.min_tu_log2,
                layout.max_tu_log2
            ],
            [4, 6, 3, 5]
        );
        assert_eq!((layout.depth_inter, layout.depth_intra), (3, 1));
    }

    #[test]
    fn h264_uses_cabac_and_eight_by_eight_transforms() {
        let h264 = coding(Codec::H264, Chroma::Yuv420, 1366, 768, 60).h264();
        assert!(h264.cabac && h264.transform_8x8);
        assert_eq!(h264.coded, Size::new(1376, 768));
        assert_eq!(h264.log2_max_frame_num, 8);
    }
}
