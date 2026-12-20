use openremote_media::{DecodeCap, StreamParams};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Engine {
    Vulkan,
    Vaapi,
    Software,
}

const PREFERENCE: [Engine; 3] = [Engine::Vulkan, Engine::Vaapi, Engine::Software];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EngineCap {
    pub(crate) engine: Engine,
    pub(crate) cap: DecodeCap,
}

pub(crate) fn choose(caps: &[EngineCap], params: &StreamParams, failed: &[Engine]) -> Engine {
    PREFERENCE
        .into_iter()
        .filter(|engine| !failed.contains(engine))
        .find(|&engine| {
            caps.iter()
                .any(|known| known.engine == engine && covers(known.cap, params))
        })
        .unwrap_or(Engine::Software)
}

pub(crate) fn advertised(caps: &[EngineCap]) -> Vec<DecodeCap> {
    let mut kept: Vec<DecodeCap> = Vec::new();
    for cap in caps.iter().map(|known| known.cap) {
        if kept
            .iter()
            .any(|other| same_format(*other, cap) && cap.max.fits_within(other.max))
        {
            continue;
        }
        kept.retain(|other| !(same_format(*other, cap) && other.max.fits_within(cap.max)));
        kept.push(cap);
    }
    kept
}

fn covers(cap: DecodeCap, params: &StreamParams) -> bool {
    cap.codec == params.codec
        && cap.chroma == params.chroma
        && cap.bit_depth == params.bit_depth
        && params.pixel_size.fits_within(cap.max)
}

fn same_format(one: DecodeCap, other: DecodeCap) -> bool {
    one.codec == other.codec && one.chroma == other.chroma && one.bit_depth == other.bit_depth
}

#[cfg(test)]
mod tests {
    use openremote_media::{Chroma, Codec, ColorSpace, Size};

    use super::*;

    const FOUR_K: Size = Size::new(3840, 2160);
    const EIGHT_K: Size = Size::new(8192, 4352);

    fn cap(engine: Engine, chroma: Chroma, bit_depth: u8, max: Size) -> EngineCap {
        EngineCap {
            engine,
            cap: DecodeCap {
                codec: Codec::Hevc,
                chroma,
                bit_depth,
                max,
            },
        }
    }

    fn stream(chroma: Chroma, bit_depth: u8, pixel_size: Size) -> StreamParams {
        StreamParams {
            codec: Codec::Hevc,
            chroma,
            bit_depth,
            pixel_size,
            fps: 60,
            color: ColorSpace::Srgb,
            ltr: false,
        }
    }

    #[test]
    fn vulkan_video_is_preferred_over_vaapi_and_software() {
        let caps = [
            cap(Engine::Software, Chroma::Yuv420, 8, FOUR_K),
            cap(Engine::Vaapi, Chroma::Yuv420, 8, FOUR_K),
            cap(Engine::Vulkan, Chroma::Yuv420, 8, FOUR_K),
        ];
        assert_eq!(
            choose(&caps, &stream(Chroma::Yuv420, 8, FOUR_K), &[]),
            Engine::Vulkan
        );
    }

    #[test]
    fn vaapi_takes_over_when_vulkan_cannot_decode_the_format() {
        let caps = [
            cap(Engine::Vulkan, Chroma::Yuv420, 8, FOUR_K),
            cap(Engine::Vaapi, Chroma::Yuv444, 8, FOUR_K),
            cap(Engine::Software, Chroma::Yuv444, 8, FOUR_K),
        ];
        assert_eq!(
            choose(&caps, &stream(Chroma::Yuv444, 8, FOUR_K), &[]),
            Engine::Vaapi
        );
    }

    #[test]
    fn a_stream_larger_than_the_hardware_limit_goes_to_another_engine() {
        let caps = [
            cap(Engine::Vulkan, Chroma::Yuv420, 8, Size::new(1920, 1088)),
            cap(Engine::Vaapi, Chroma::Yuv420, 8, FOUR_K),
        ];
        assert_eq!(
            choose(&caps, &stream(Chroma::Yuv420, 8, FOUR_K), &[]),
            Engine::Vaapi
        );
    }

    #[test]
    fn an_engine_that_failed_is_not_chosen_again() {
        let caps = [
            cap(Engine::Vulkan, Chroma::Yuv420, 8, FOUR_K),
            cap(Engine::Vaapi, Chroma::Yuv420, 8, FOUR_K),
        ];
        let params = stream(Chroma::Yuv420, 8, FOUR_K);
        assert_eq!(choose(&caps, &params, &[Engine::Vulkan]), Engine::Vaapi);
        assert_eq!(
            choose(&caps, &params, &[Engine::Vulkan, Engine::Vaapi]),
            Engine::Software
        );
    }

    #[test]
    fn software_is_the_last_resort_even_beyond_its_advertised_size() {
        let caps = [cap(Engine::Software, Chroma::Yuv420, 8, FOUR_K)];
        assert_eq!(
            choose(&caps, &stream(Chroma::Yuv420, 8, EIGHT_K), &[]),
            Engine::Software
        );
    }

    #[test]
    fn the_bit_depth_must_match_exactly() {
        let caps = [cap(Engine::Vulkan, Chroma::Yuv422, 8, FOUR_K)];
        assert_eq!(
            choose(&caps, &stream(Chroma::Yuv422, 10, FOUR_K), &[]),
            Engine::Software
        );
    }

    #[test]
    fn a_cap_inside_a_larger_one_of_the_same_format_is_not_advertised() {
        let caps = [
            cap(Engine::Vulkan, Chroma::Yuv420, 8, EIGHT_K),
            cap(Engine::Software, Chroma::Yuv420, 8, FOUR_K),
            cap(Engine::Software, Chroma::Yuv444, 8, FOUR_K),
        ];
        assert_eq!(advertised(&caps), vec![caps[0].cap, caps[2].cap]);
    }

    #[test]
    fn caps_that_each_reach_further_in_one_direction_are_both_advertised() {
        let wide = cap(Engine::Vaapi, Chroma::Yuv420, 8, Size::new(4096, 2048));
        let tall = cap(Engine::Software, Chroma::Yuv420, 8, FOUR_K);
        assert_eq!(advertised(&[wide, tall]), vec![wide.cap, tall.cap]);
    }

    #[test]
    fn a_smaller_cap_listed_first_gives_way_to_a_larger_one() {
        let small = cap(Engine::Software, Chroma::Yuv420, 8, FOUR_K);
        let large = cap(Engine::Vulkan, Chroma::Yuv420, 8, EIGHT_K);
        assert_eq!(advertised(&[small, large, small]), vec![large.cap]);
    }
}
