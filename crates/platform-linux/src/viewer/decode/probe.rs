use std::sync::{Arc, OnceLock};

use openremote_media::{Chroma, Codec, DecodeCap, Size};

use super::{
    engine::{Engine, EngineCap, advertised},
    ffmpeg::{Decoded, Decoder},
    vaapi, vulkan,
};
use crate::viewer::{
    clips::{CLIPS, Clip},
    gpu::Gpu,
    planes,
    render::{Renderer, Target},
};

const PROBE_FRAMES: usize = 5;
const SOFTWARE_LIMIT: Size = Size::new(3840, 2160);
const COLOUR_TOLERANCE: i32 = 8;

type Limit = fn(&Gpu, Codec, Chroma, u8, Size) -> Option<Size>;

static SOFTWARE: OnceLock<Vec<EngineCap>> = OnceLock::new();

pub fn decode_caps() -> Vec<DecodeCap> {
    let caps = Gpu::existing().map_or_else(|| software().to_vec(), |gpu| engine_caps(&gpu));
    advertised(&caps)
}

pub(crate) fn engine_caps(gpu: &Arc<Gpu>) -> Vec<EngineCap> {
    let mut caps = gpu.hardware.get_or_init(|| hardware(gpu)).clone();
    caps.extend_from_slice(software());
    caps
}

fn software() -> &'static [EngineCap] {
    SOFTWARE.get_or_init(|| {
        CLIPS
            .iter()
            .filter(|clip| decodes_in_software(clip))
            .map(|clip| EngineCap {
                engine: Engine::Software,
                cap: cap_of(clip, SOFTWARE_LIMIT),
            })
            .collect()
    })
}

fn hardware(gpu: &Arc<Gpu>) -> Vec<EngineCap> {
    let engines: [(Engine, Limit); 2] = [(Engine::Vulkan, vulkan::limit), (Engine::Vaapi, vaapi::limit)];
    let mut found = Vec::new();
    for clip in &CLIPS {
        for (engine, limit) in engines {
            if let Some(max) = limit(gpu, clip.codec, clip.chroma, clip.bit_depth, clip.size)
                && shows_in_hardware(engine, clip, gpu)
            {
                found.push(EngineCap {
                    engine,
                    cap: cap_of(clip, max),
                });
            }
        }
    }
    found
}

const fn cap_of(clip: &Clip, max: Size) -> DecodeCap {
    DecodeCap {
        codec: clip.codec,
        chroma: clip.chroma,
        bit_depth: clip.bit_depth,
        max,
    }
}

fn decodes_in_software(clip: &Clip) -> bool {
    let Ok(mut decoder) = Decoder::open(Engine::Software, clip.codec, None) else {
        return false;
    };
    (0..PROBE_FRAMES).all(|_| match decoder.decode(clip.data) {
        Ok(Some(Decoded::Memory(picture))) => {
            picture.size == clip.size
                && picture.bit_depth == clip.bit_depth
                && picture.chroma_size == planes::chroma_size(clip.size, clip.chroma)
        }
        _ => false,
    })
}

fn shows_in_hardware(engine: Engine, clip: &Clip, gpu: &Arc<Gpu>) -> bool {
    let Ok(mut decoder) = Decoder::open(engine, clip.codec, Some(gpu)) else {
        return false;
    };
    let mut last = None;
    for _ in 0..PROBE_FRAMES {
        match decoder.decode(clip.data) {
            Ok(Some(frame @ Decoded::Device(_))) => last = Some(frame),
            _ => return false,
        }
    }
    last.is_some_and(|decoded| shows_colour(gpu, clip, &decoded))
}

fn shows_colour(gpu: &Arc<Gpu>, clip: &Clip, decoded: &Decoded) -> bool {
    let chroma = planes::chroma_size(clip.size, clip.chroma);
    let (Ok(mut renderer), Ok(target)) = (
        Renderer::new(gpu, clip.size, chroma, clip.bit_depth),
        Target::offscreen(gpu, clip.size),
    ) else {
        return false;
    };
    renderer
        .upload(decoded)
        .and_then(|()| renderer.draw(&target))
        .and_then(|()| renderer.read_back(&target))
        .is_ok_and(|rgba| centre_matches(&rgba, clip.size, clip.rgb))
}

fn centre_matches(rgba: &[u8], size: Size, expected: [u8; 3]) -> bool {
    let at = (size.h as usize / 2 * size.w as usize + size.w as usize / 2) * 4;
    rgba.get(at..at + 3).is_some_and(|found| {
        found
            .iter()
            .zip(expected)
            .all(|(found, wanted)| (i32::from(*found) - i32::from(wanted)).abs() <= COLOUR_TOLERANCE)
    })
}

#[cfg(test)]
mod tests {
    use openremote_media::bitstream::RECORDED;

    use super::*;

    #[test]
    fn every_stream_the_negotiation_may_pick_is_probed_by_really_decoding_it() {
        let caps = advertised(software());
        let has = |codec, chroma, bit_depth| {
            caps.iter()
                .any(|cap| cap.codec == codec && cap.chroma == chroma && cap.bit_depth == bit_depth)
        };
        assert!(has(Codec::Hevc, Chroma::Yuv444, 8));
        assert!(has(Codec::Hevc, Chroma::Yuv422, 10));
        assert!(has(Codec::Hevc, Chroma::Yuv420, 8));
        assert!(has(Codec::H264, Chroma::Yuv420, 8));
        assert!(caps.iter().all(|cap| cap.max == SOFTWARE_LIMIT));
    }

    #[test]
    fn without_a_presenter_gpu_only_software_decoding_is_advertised() {
        if Gpu::existing().is_none() {
            assert_eq!(decode_caps(), advertised(software()));
        }
    }

    #[test]
    fn a_stream_the_decoder_cannot_read_is_not_a_capability() {
        let broken = Clip {
            data: &[0, 0, 1, 0x65, 0xff],
            ..CLIPS[3]
        };
        assert!(!decodes_in_software(&broken));
    }

    #[test]
    fn the_recorded_keyframes_decode_in_software_with_their_layout() {
        for keyframe in &RECORDED {
            let mut decoder = Decoder::open(Engine::Software, keyframe.codec, None).unwrap();
            let Some(Decoded::Memory(picture)) = decoder.decode(keyframe.annexb).unwrap() else {
                panic!("{:?} {:?} gave no picture", keyframe.codec, keyframe.chroma);
            };
            assert_eq!(picture.size, Size::new(128, 72));
            assert_eq!(picture.bit_depth, keyframe.bit_depth);
            assert_eq!(
                picture.chroma_size,
                planes::chroma_size(picture.size, keyframe.chroma)
            );
        }
    }

    #[test]
    fn the_centre_pixel_decides_whether_a_probe_showed_its_colour() {
        let size = Size::new(3, 3);
        let mut rgba = vec![0u8; 3 * 3 * 4];
        rgba[16..19].copy_from_slice(&[250, 4, 0]);
        assert!(centre_matches(&rgba, size, [255, 0, 0]));
        assert!(!centre_matches(&rgba, size, [0, 0, 255]));
        assert!(!centre_matches(&rgba[..8], size, [255, 0, 0]));
    }

    #[test]
    #[ignore = "needs Mesa lavapipe as the only Vulkan device and no VA-API driver"]
    fn a_gpu_without_video_decode_advertises_only_software() {
        let gpu = Gpu::new().unwrap();
        assert_eq!(gpu.video_family, None);
        assert_eq!(engine_caps(&gpu), software().to_vec());
    }

    #[test]
    #[ignore = "needs a GPU with Vulkan Video or VA-API HEVC/H.264 decode"]
    fn every_verified_hardware_format_shows_its_clip_colour() {
        let gpu = Gpu::new().unwrap();
        let hardware: Vec<EngineCap> = engine_caps(&gpu)
            .into_iter()
            .filter(|known| known.engine != Engine::Software)
            .collect();
        assert_ne!(hardware.len(), 0);
        for known in hardware {
            let clip = CLIPS
                .iter()
                .find(|clip| cap_of(clip, known.cap.max) == known.cap)
                .unwrap();
            assert!(shows_in_hardware(known.engine, clip, &gpu), "{known:?}");
        }
    }
}
