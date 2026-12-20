use openremote_media::{Chroma, Size};

const MIN_BITSTREAM: u64 = 1 << 20;

pub(crate) fn picture_size(size: Size, chroma: Chroma) -> Size {
    let (unit_w, unit_h) = match chroma {
        Chroma::Yuv420 => (2, 2),
        Chroma::Yuv422 => (2, 1),
        Chroma::Yuv444 => (1, 1),
    };
    Size::new(size.w.next_multiple_of(unit_w), size.h.next_multiple_of(unit_h))
}

pub(crate) fn target_size(picture: Size, multiple: Size) -> Size {
    Size::new(
        picture.w.next_multiple_of(multiple.w.max(1)),
        picture.h.next_multiple_of(multiple.h.max(1)),
    )
}

pub(crate) fn fits(size: Size, max: Size) -> bool {
    size.w <= max.w && size.h <= max.h
}

pub(crate) fn bitstream_capacity(size: Size, chroma: Chroma, alignment: u32) -> u64 {
    let samples = u64::from(size.w) * u64::from(size.h);
    let raw = match chroma {
        Chroma::Yuv420 => samples * 3 / 2,
        Chroma::Yuv422 => samples * 2,
        Chroma::Yuv444 => samples * 3,
    };
    aligned(raw.max(MIN_BITSTREAM), alignment)
}

pub(crate) fn aligned(value: u64, alignment: u32) -> u64 {
    value.next_multiple_of(u64::from(alignment.max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsampled_pictures_round_up_to_whole_chroma_samples() {
        let cases = [
            (Size::new(1920, 1080), Chroma::Yuv420, Size::new(1920, 1080)),
            (Size::new(1365, 767), Chroma::Yuv420, Size::new(1366, 768)),
            (Size::new(1365, 767), Chroma::Yuv444, Size::new(1365, 767)),
            (Size::new(1365, 767), Chroma::Yuv422, Size::new(1366, 767)),
        ];
        for (size, chroma, expected) in cases {
            assert_eq!(picture_size(size, chroma), expected, "{size:?} {chroma:?}");
        }
    }

    #[test]
    fn the_encoded_target_meets_the_driver_resolution_multiples() {
        let cases = [
            (Size::new(1366, 768), Size::new(2, 2), Size::new(1366, 768)),
            (Size::new(1366, 768), Size::new(64, 16), Size::new(1408, 768)),
            (Size::new(1920, 1080), Size::new(16, 16), Size::new(1920, 1088)),
            (Size::new(1920, 1080), Size::new(0, 0), Size::new(1920, 1080)),
        ];
        for (picture, multiple, expected) in cases {
            assert_eq!(
                target_size(picture, multiple),
                expected,
                "{picture:?} {multiple:?}"
            );
        }
    }

    #[test]
    fn a_size_fits_only_when_both_sides_are_within_the_maximum() {
        let max = Size::new(4096, 2304);
        assert!(fits(Size::new(4096, 2304), max));
        assert!(fits(Size::new(1920, 1080), max));
        assert!(!fits(Size::new(4097, 1080), max));
        assert!(!fits(Size::new(1920, 2305), max));
    }

    #[test]
    fn the_bitstream_buffer_holds_an_uncompressed_frame_rounded_to_the_alignment() {
        let cases = [
            (Size::new(3840, 2160), Chroma::Yuv444, 256, 24_883_200),
            (Size::new(1920, 1080), Chroma::Yuv420, 4096, 3_112_960),
            (Size::new(64, 64), Chroma::Yuv420, 0, 1 << 20),
        ];
        for (size, chroma, alignment, expected) in cases {
            let capacity = bitstream_capacity(size, chroma, alignment);
            assert_eq!(capacity, expected, "{size:?} {chroma:?}");
            assert_eq!(capacity % u64::from(alignment.max(1)), 0);
        }
    }
}
