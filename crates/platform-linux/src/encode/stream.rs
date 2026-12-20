use openremote_media::{Codec, bitstream::SpsFormat};

pub(super) fn with_parameter_sets(codec: Codec, parameter_sets: &[u8], keyframe: Vec<u8>) -> Vec<u8> {
    if SpsFormat::find_in_annexb(codec, &keyframe).is_some() {
        keyframe
    } else {
        [parameter_sets, &keyframe].concat()
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{Chroma, ColorSpace, Size};

    use super::*;
    use crate::headers::{Coding, HevcTools, parameter_sets};

    fn headers(codec: Codec) -> Vec<u8> {
        parameter_sets(
            Coding {
                codec,
                chroma: Chroma::Yuv420,
                size: Size::new(1280, 720),
                fps: 60,
                color: ColorSpace::Srgb,
            },
            HevcTools::default(),
        )
    }

    #[test]
    fn a_keyframe_from_a_driver_that_drops_our_headers_gets_them_prepended() {
        let stream = headers(Codec::H264);
        let slice = vec![0, 0, 0, 1, 0x65, 0x88, 0x84];
        assert_eq!(
            with_parameter_sets(Codec::H264, &stream, slice.clone()),
            [stream, slice].concat()
        );
    }

    #[test]
    fn a_keyframe_that_already_carries_its_headers_is_left_alone() {
        for codec in [Codec::H264, Codec::Hevc] {
            let stream = headers(codec);
            let complete = [stream.clone(), vec![0, 0, 0, 1, 0x65, 1]].concat();
            assert_eq!(with_parameter_sets(codec, &stream, complete.clone()), complete);
        }
    }
}
