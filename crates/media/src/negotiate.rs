use crate::types::{Chroma, Codec, CodecCaps, DecodeCap, EncodeCap, Size};

const MIN_FPS: u32 = 30;

type Rung = (Codec, Chroma, u8);

const LADDER: [Rung; 4] = [
    (Codec::Hevc, Chroma::Yuv444, 8),
    (Codec::Hevc, Chroma::Yuv422, 10),
    (Codec::Hevc, Chroma::Yuv420, 8),
    (Codec::H264, Chroma::Yuv420, 8),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub pixel_size: Size,
    pub fps: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Link {
    pub ltr: bool,
    pub refine: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Negotiated {
    pub codec: Codec,
    pub chroma: Chroma,
    pub bit_depth: u8,
    pub pixel_size: Size,
    pub fps: u32,
    pub ltr: bool,
    pub refine: bool,
}

pub fn negotiate(host: &CodecCaps, viewer: &CodecCaps, target: Target, link: Link) -> Option<Negotiated> {
    LADDER
        .iter()
        .find_map(|&rung| at_full_size(host, viewer, rung, target, link))
        .or_else(|| scaled_to_fit(host, viewer, target, link))
}

fn fit_within(size: Size, limit: Size) -> Size {
    if size.fits_within(limit) {
        return size;
    }
    let (w, h) = (u64::from(size.w), u64::from(size.h));
    let (limit_w, limit_h) = (u64::from(limit.w), u64::from(limit.h));
    let (fit_w, fit_h) = if limit_w * h <= limit_h * w {
        (limit_w, h * limit_w / w.max(1))
    } else {
        (w * limit_h / h.max(1), limit_h)
    };
    let even = |side: u64| u32::try_from(side & !1).unwrap_or(u32::MAX).max(2);
    Size::new(even(fit_w), even(fit_h))
}

fn at_full_size(
    host: &CodecCaps,
    viewer: &CodecCaps,
    rung: Rung,
    target: Target,
    link: Link,
) -> Option<Negotiated> {
    let encode = encoders(&host.encode, rung, target)
        .filter(|cap| target.pixel_size.fits_within(cap.max))
        .max_by_key(|cap| (cap.max_fps.min(target.fps), cap.ltr))?;
    decoders(&viewer.decode, rung).find(|cap| target.pixel_size.fits_within(cap.max))?;
    Some(chosen(rung, encode, target.pixel_size, target, link))
}

fn scaled_to_fit(host: &CodecCaps, viewer: &CodecCaps, target: Target, link: Link) -> Option<Negotiated> {
    LADDER
        .iter()
        .filter_map(|&rung| {
            let decode = decoders(&viewer.decode, rung).max_by_key(|cap| area(cap.max))?;
            encoders(&host.encode, rung, target)
                .map(|cap| (fit_within(target.pixel_size, smaller(cap.max, decode.max)), cap))
                .max_by_key(|&(size, cap)| (area(size), cap.max_fps.min(target.fps), cap.ltr))
                .map(|(size, cap)| chosen(rung, cap, size, target, link))
        })
        .fold(None, |best: Option<Negotiated>, next| match best {
            Some(best) if area(best.pixel_size) >= area(next.pixel_size) => Some(best),
            _ => Some(next),
        })
}

fn chosen(rung: Rung, encode: &EncodeCap, pixel_size: Size, target: Target, link: Link) -> Negotiated {
    let (codec, chroma, bit_depth) = rung;
    Negotiated {
        codec,
        chroma,
        bit_depth,
        pixel_size,
        fps: target.fps.min(encode.max_fps),
        ltr: link.ltr && encode.ltr,
        refine: link.refine && chroma != Chroma::Yuv444 && pixel_size == target.pixel_size,
    }
}

fn encoders(caps: &[EncodeCap], rung: Rung, target: Target) -> impl Iterator<Item = &EncodeCap> {
    let (codec, chroma, bit_depth) = rung;
    caps.iter()
        .filter(move |cap| cap.codec == codec && cap.chroma == chroma && cap.bit_depth == bit_depth)
        .filter(move |cap| cap.max_fps >= target.fps.min(MIN_FPS))
}

fn decoders(caps: &[DecodeCap], rung: Rung) -> impl Iterator<Item = &DecodeCap> {
    let (codec, chroma, bit_depth) = rung;
    caps.iter()
        .filter(move |cap| cap.codec == codec && cap.chroma == chroma && cap.bit_depth == bit_depth)
}

fn smaller(a: Size, b: Size) -> Size {
    Size::new(a.w.min(b.w), a.h.min(b.h))
}

fn area(size: Size) -> u64 {
    u64::from(size.w) * u64::from(size.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UHD: Size = Size::new(3840, 2160);
    const FIVE_K: Size = Size::new(5120, 2880);

    fn enc(codec: Codec, chroma: Chroma, bit_depth: u8, max: Size, max_fps: u32, ltr: bool) -> EncodeCap {
        EncodeCap {
            codec,
            chroma,
            bit_depth,
            max,
            max_fps,
            ltr,
        }
    }

    fn dec(codec: Codec, chroma: Chroma, bit_depth: u8, max: Size) -> DecodeCap {
        DecodeCap {
            codec,
            chroma,
            bit_depth,
            max,
        }
    }

    fn host(encode: Vec<EncodeCap>) -> CodecCaps {
        CodecCaps {
            encode,
            ..CodecCaps::default()
        }
    }

    fn viewer(decode: Vec<DecodeCap>) -> CodecCaps {
        CodecCaps {
            decode,
            ..CodecCaps::default()
        }
    }

    fn everything_decoder() -> CodecCaps {
        viewer(
            LADDER
                .iter()
                .map(|&(codec, chroma, depth)| dec(codec, chroma, depth, FIVE_K))
                .collect(),
        )
    }

    const LINK: Link = Link {
        ltr: true,
        refine: true,
    };
    const TARGET: Target = Target {
        pixel_size: UHD,
        fps: 60,
    };

    #[test]
    fn prefers_hevc_444_without_refine() {
        let host = host(vec![
            enc(Codec::Hevc, Chroma::Yuv444, 8, FIVE_K, 60, false),
            enc(Codec::Hevc, Chroma::Yuv420, 8, FIVE_K, 60, false),
        ]);
        let chosen = negotiate(&host, &everything_decoder(), TARGET, LINK).unwrap();
        assert_eq!(
            (chosen.codec, chosen.chroma, chosen.refine),
            (Codec::Hevc, Chroma::Yuv444, false)
        );
    }

    #[test]
    fn falls_back_to_422_ten_bit_with_refine() {
        let host = host(vec![
            enc(Codec::Hevc, Chroma::Yuv422, 10, FIVE_K, 60, false),
            enc(Codec::Hevc, Chroma::Yuv420, 8, FIVE_K, 60, false),
        ]);
        let chosen = negotiate(&host, &everything_decoder(), TARGET, LINK).unwrap();
        assert_eq!(
            (chosen.chroma, chosen.bit_depth, chosen.refine),
            (Chroma::Yuv422, 10, true)
        );
    }

    #[test]
    fn skips_combinations_the_viewer_cannot_decode() {
        let host = host(vec![
            enc(Codec::Hevc, Chroma::Yuv444, 8, FIVE_K, 60, false),
            enc(Codec::H264, Chroma::Yuv420, 8, UHD, 60, false),
        ]);
        let viewer = viewer(vec![dec(Codec::H264, Chroma::Yuv420, 8, UHD)]);
        let chosen = negotiate(&host, &viewer, TARGET, LINK).unwrap();
        assert_eq!(
            (chosen.codec, chosen.chroma, chosen.refine),
            (Codec::H264, Chroma::Yuv420, true)
        );
    }

    #[test]
    fn lowers_fps_before_leaving_a_combination() {
        let host = host(vec![enc(Codec::Hevc, Chroma::Yuv444, 8, UHD, 45, false)]);
        let chosen = negotiate(&host, &everything_decoder(), TARGET, LINK).unwrap();
        assert_eq!((chosen.chroma, chosen.fps), (Chroma::Yuv444, 45));
    }

    #[test]
    fn leaves_a_combination_below_the_fps_floor() {
        let host = host(vec![
            enc(Codec::Hevc, Chroma::Yuv444, 8, UHD, 24, false),
            enc(Codec::Hevc, Chroma::Yuv420, 8, UHD, 60, false),
        ]);
        let chosen = negotiate(&host, &everything_decoder(), TARGET, LINK).unwrap();
        assert_eq!((chosen.chroma, chosen.fps), (Chroma::Yuv420, 60));
    }

    #[test]
    fn leaves_a_combination_when_the_size_does_not_fit() {
        let host = host(vec![
            enc(Codec::Hevc, Chroma::Yuv444, 8, Size::new(4096, 2304), 60, false),
            enc(Codec::Hevc, Chroma::Yuv420, 8, Size::new(8192, 4320), 60, false),
        ]);
        let target = Target {
            pixel_size: FIVE_K,
            fps: 60,
        };
        let chosen = negotiate(&host, &everything_decoder(), target, LINK).unwrap();
        assert_eq!(chosen.chroma, Chroma::Yuv420);
    }

    #[test]
    fn picks_the_faster_of_two_encoders_for_one_combination() {
        let host = host(vec![
            enc(Codec::Hevc, Chroma::Yuv444, 8, UHD, 30, true),
            enc(Codec::Hevc, Chroma::Yuv444, 8, UHD, 60, false),
        ]);
        let chosen = negotiate(&host, &everything_decoder(), TARGET, LINK).unwrap();
        assert_eq!((chosen.fps, chosen.ltr), (60, false));
    }

    #[test]
    fn ltr_and_refine_need_both_sides() {
        let host = host(vec![enc(Codec::Hevc, Chroma::Yuv420, 8, UHD, 60, true)]);
        let chosen = negotiate(&host, &everything_decoder(), TARGET, Link::default()).unwrap();
        assert_eq!((chosen.ltr, chosen.refine), (false, false));
        let chosen = negotiate(&host, &everything_decoder(), TARGET, LINK).unwrap();
        assert_eq!((chosen.ltr, chosen.refine), (true, true));
    }

    #[test]
    fn a_size_that_fits_is_kept_and_a_larger_one_shrinks_to_even_sides_of_the_same_shape() {
        let cases = [
            (UHD, UHD, UHD),
            (
                Size::new(2560, 1600),
                Size::new(1920, 1080),
                Size::new(1728, 1080),
            ),
            (Size::new(6016, 3384), FIVE_K, FIVE_K),
            (
                Size::new(3000, 1999),
                Size::new(1920, 1080),
                Size::new(1620, 1080),
            ),
            (Size::new(1080, 2400), Size::new(4096, 1080), Size::new(486, 1080)),
            (Size::new(7680, 2160), UHD, Size::new(3840, 1080)),
        ];
        for (size, limit, expected) in cases {
            assert_eq!(fit_within(size, limit), expected, "{size:?} in {limit:?}");
        }
    }

    #[test]
    fn a_display_larger_than_every_encoder_is_streamed_scaled_to_fit_without_refine() {
        let host = host(vec![enc(
            Codec::Hevc,
            Chroma::Yuv420,
            8,
            Size::new(1920, 1080),
            60,
            true,
        )]);
        let target = Target {
            pixel_size: Size::new(2560, 1600),
            fps: 60,
        };
        let chosen = negotiate(&host, &everything_decoder(), target, LINK).unwrap();
        assert_eq!(
            (chosen.chroma, chosen.pixel_size, chosen.refine, chosen.ltr),
            (Chroma::Yuv420, Size::new(1728, 1080), false, true)
        );
    }

    #[test]
    fn scaling_keeps_the_most_pixels_and_breaks_ties_by_the_ladder() {
        let target = Target {
            pixel_size: Size::new(7680, 4320),
            fps: 60,
        };
        let host_caps = host(vec![
            enc(Codec::Hevc, Chroma::Yuv444, 8, Size::new(1920, 1080), 60, false),
            enc(Codec::Hevc, Chroma::Yuv420, 8, UHD, 60, false),
            enc(Codec::H264, Chroma::Yuv420, 8, UHD, 60, false),
        ]);
        let chosen = negotiate(&host_caps, &everything_decoder(), target, LINK).unwrap();
        assert_eq!(
            (chosen.codec, chosen.chroma, chosen.pixel_size),
            (Codec::Hevc, Chroma::Yuv420, UHD)
        );
        let host_caps = host(vec![
            enc(Codec::H264, Chroma::Yuv420, 8, UHD, 60, false),
            enc(Codec::Hevc, Chroma::Yuv444, 8, UHD, 60, false),
        ]);
        let chosen = negotiate(&host_caps, &everything_decoder(), target, LINK).unwrap();
        assert_eq!((chosen.chroma, chosen.pixel_size), (Chroma::Yuv444, UHD));
    }

    #[test]
    fn within_a_combination_scaling_takes_the_largest_tier_fast_enough() {
        let host = host(vec![
            enc(Codec::Hevc, Chroma::Yuv444, 8, Size::new(2560, 1440), 120, false),
            enc(Codec::Hevc, Chroma::Yuv444, 8, UHD, 60, false),
            enc(Codec::Hevc, Chroma::Yuv444, 8, FIVE_K, 24, false),
        ]);
        let target = Target {
            pixel_size: Size::new(6016, 3384),
            fps: 60,
        };
        let chosen = negotiate(&host, &everything_decoder(), target, LINK).unwrap();
        assert_eq!((chosen.pixel_size, chosen.fps), (UHD, 60));
    }

    #[test]
    fn the_decoder_limit_also_bounds_the_scaled_size() {
        let host = host(vec![enc(Codec::Hevc, Chroma::Yuv444, 8, FIVE_K, 60, false)]);
        let viewer = viewer(vec![dec(Codec::Hevc, Chroma::Yuv444, 8, UHD)]);
        let target = Target {
            pixel_size: Size::new(6016, 3384),
            fps: 60,
        };
        let chosen = negotiate(&host, &viewer, target, LINK).unwrap();
        assert_eq!(chosen.pixel_size, UHD);
    }

    #[test]
    fn nothing_in_common_is_none() {
        let host = host(vec![enc(Codec::Hevc, Chroma::Yuv444, 8, UHD, 60, false)]);
        let viewer = viewer(vec![dec(Codec::H264, Chroma::Yuv420, 8, UHD)]);
        assert_eq!(negotiate(&host, &viewer, TARGET, LINK), None);
    }
}
