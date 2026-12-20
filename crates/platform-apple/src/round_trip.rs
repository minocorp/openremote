use objc2_core_video::CVPixelBufferGetPixelFormatType;
use openremote_media::{
    Chroma, Codec, Rect,
    bitstream::{NalKind, SpsFormat, nal_units},
};

use crate::{
    decoder::{Decoder, output_pixel_format},
    fixture::{SCROLL_PER_FRAME, SIZE, encode_all, encode_with_keyframes, mean_error, source_bgra},
    pixels,
    probe::{Candidate, encode_probe::LADDER},
    render::{self, Pipeline, Renderer},
};

fn decoder_for(candidate: Candidate) -> Decoder {
    Decoder::new(candidate.codec, candidate.chroma, candidate.bit_depth)
}

#[test]
fn every_ladder_entry_encodes_with_its_own_chroma_in_the_bitstream() {
    for candidate in LADDER {
        let samples = encode_all(candidate, 1);
        let expected = SpsFormat {
            chroma: candidate.chroma,
            bit_depth: candidate.bit_depth,
        };
        assert_eq!(samples[0].format, Some(expected), "{candidate:?}");
    }
}

#[test]
fn only_the_first_frame_is_a_keyframe_and_parameter_sets_lead_it() {
    let samples = encode_all(LADDER[0], 20);
    assert_eq!(samples.len(), 20);
    assert!(samples[0].keyframe);
    assert!(
        samples[1..]
            .iter()
            .all(|sample| !sample.keyframe && sample.format.is_none())
    );
    assert_eq!(&samples[0].annexb[..5], &[0, 0, 0, 1, 0x40]);
}

#[test]
fn a_requested_keyframe_carries_parameter_sets_again() {
    for candidate in [LADDER[0], Candidate::new(Codec::H264, Chroma::Yuv420, 8)] {
        let samples = encode_with_keyframes(candidate, 6, &[0, 3]);
        let keyframes: Vec<bool> = samples.iter().map(|sample| sample.keyframe).collect();
        assert_eq!(
            keyframes,
            [true, false, false, true, false, false],
            "{candidate:?}"
        );
        let first_nal = nal_units(&samples[3].annexb).next().unwrap();
        assert!(
            NalKind::of(candidate.codec, first_nal).is_parameter_set(),
            "{candidate:?}"
        );
        assert!(samples[3].format.is_some());
    }
}

#[test]
fn decoded_frames_use_the_planar_format_of_their_chroma() {
    for candidate in LADDER {
        let mut decoder = decoder_for(candidate);
        for sample in encode_all(candidate, 3) {
            let image = decoder.decode(&sample.annexb).unwrap().unwrap();
            assert_eq!(image.size(), SIZE);
            assert_eq!(
                CVPixelBufferGetPixelFormatType(image.buffer()),
                output_pixel_format(candidate.chroma, candidate.bit_depth)
            );
        }
    }
}

#[test]
fn a_decoded_and_presented_444_frame_matches_the_source_pixels() {
    let mut decoder = decoder_for(LADDER[0]);
    let renderer = Renderer::new(Pipeline::new().unwrap(), SIZE).unwrap();
    let target = renderer.offscreen_target(SIZE).unwrap();
    for (frame, sample) in (0..).zip(encode_all(LADDER[0], 4)) {
        let image = decoder.decode(&sample.annexb).unwrap().unwrap();
        renderer.draw(&image, &target).unwrap().finish();
        let error = mean_error(
            &render::read_bgra(&target),
            &source_bgra(frame * SCROLL_PER_FRAME),
        );
        assert!(error < 2.0, "frame {frame}: mean error {error}");
    }
}

#[test]
fn subsampled_frames_stay_close_to_the_source() {
    for candidate in &LADDER[1..] {
        let mut decoder = decoder_for(*candidate);
        let renderer = Renderer::new(Pipeline::new().unwrap(), SIZE).unwrap();
        let target = renderer.offscreen_target(SIZE).unwrap();
        let image = decoder
            .decode(&encode_all(*candidate, 1)[0].annexb)
            .unwrap()
            .unwrap();
        renderer.draw(&image, &target).unwrap().finish();
        let error = mean_error(&render::read_bgra(&target), &source_bgra(0));
        assert!(error < 8.0, "{candidate:?}: mean error {error}");
    }
}

#[test]
fn a_refined_tile_replaces_the_video_pixels_exactly() {
    let candidate = LADDER[2];
    let mut decoder = decoder_for(candidate);
    let renderer = Renderer::new(Pipeline::new().unwrap(), SIZE).unwrap();
    let target = renderer.offscreen_target(SIZE).unwrap();
    let image = decoder
        .decode(&encode_all(candidate, 1)[0].annexb)
        .unwrap()
        .unwrap();
    let source = source_bgra(0);
    let whole = Rect::new(0, 0, SIZE.w, SIZE.h);
    let mut rgba = pixels::bgra_to_rgba(&source, SIZE.w as usize * 4, whole);
    renderer.upload_overlay(whole, &mut rgba);
    renderer.draw(&image, &target).unwrap().finish();
    assert_eq!(mean_error(&render::read_bgra(&target), &source), 0.0);
    renderer.clear_overlay(whole);
    renderer.draw(&image, &target).unwrap().finish();
    assert!(mean_error(&render::read_bgra(&target), &source) > 0.0);
}

#[test]
fn a_smaller_target_is_letterboxed_and_filled_with_the_scaled_frame() {
    let candidate = LADDER[0];
    let mut decoder = decoder_for(candidate);
    let renderer = Renderer::new(Pipeline::new().unwrap(), SIZE).unwrap();
    let target = renderer
        .offscreen_target(openremote_media::Size::new(160, 160))
        .unwrap();
    let image = decoder
        .decode(&encode_all(candidate, 1)[0].annexb)
        .unwrap()
        .unwrap();
    renderer.draw(&image, &target).unwrap().finish();
    let pixels = render::read_bgra(&target);
    let row = |y: usize| &pixels[y * 160 * 4..(y + 1) * 160 * 4];
    assert!(
        row(0)
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [0, 0, 0, 255])
    );
    assert!(
        row(159)
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [0, 0, 0, 255])
    );
    assert!(
        row(80)
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| *pixel != [0, 0, 0, 255])
    );
}

#[test]
fn every_frame_comes_out_before_the_next_one_goes_in() {
    use std::sync::mpsc;
    for candidate in LADDER {
        let config = crate::encoder::EncoderConfig {
            codec: candidate.codec,
            chroma: candidate.chroma,
            bit_depth: candidate.bit_depth,
            size: SIZE,
            fps: 60,
            bitrate: 10_000_000,
            color: openremote_media::ColorSpace::Srgb,
        };
        let encoder = crate::encoder::Encoder::new(&config).unwrap();
        let (sender, outputs) = mpsc::channel();
        for frame in 0..4u32 {
            let image = crate::fixture::code_screen(frame * SCROLL_PER_FRAME);
            let done = sender.clone();
            encoder
                .encode(
                    image.buffer(),
                    u64::from(frame) * 16_667,
                    frame == 0,
                    move |result| {
                        let _ = done.send(result.unwrap().is_some());
                    },
                )
                .unwrap();
            assert!(
                outputs
                    .recv_timeout(std::time::Duration::from_millis(500))
                    .unwrap(),
                "{candidate:?} frame {frame}"
            );
        }
    }
}
