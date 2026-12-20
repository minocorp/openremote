use objc2::rc::Retained;
use objc2_quartz_core::CAMetalLayer;
use openremote_media::{Chroma, Codec, EncodedFrame, RefineTile, Size, StreamParams};

use super::*;
use crate::{
    encoder::EncodedSample,
    fixture::{SIZE, bgra_to_rgba, crop, decode_png, encode_all, mean_error, source_bgra},
    probe::{Candidate, encode_probe::LADDER},
};

fn params(candidate: Candidate) -> StreamParams {
    StreamParams {
        codec: candidate.codec,
        chroma: candidate.chroma,
        bit_depth: candidate.bit_depth,
        pixel_size: SIZE,
        fps: 60,
        color: ColorSpace::Srgb,
        ltr: false,
    }
}

fn frame(index: u32, sample: EncodedSample) -> EncodedFrame {
    EncodedFrame {
        epoch: 1,
        frame: index,
        keyframe: sample.keyframe,
        ltr: false,
        capture_us: 0,
        ready_us: 0,
        data: Bytes::from(sample.annexb),
    }
}

#[derive(Debug, Clone, Default)]
struct Told(Arc<Mutex<Vec<Option<CallError>>>>);

impl Told {
    fn heard(&self) -> Vec<Option<CallError>> {
        self.0.lock().unwrap().clone()
    }
}

impl PresenterSink for Told {
    fn failed(&self, error: CallError) {
        self.0.lock().unwrap().push(Some(error));
    }

    fn request_keyframe(&self) {
        self.0.lock().unwrap().push(None);
    }
}

fn attach_telling(
    layer: &Retained<CAMetalLayer>,
    size: Size,
    scale_milli: u32,
    told: &Told,
) -> Box<dyn Presenter> {
    let factory = MetalPresenterFactory::new().unwrap();
    let handle = Retained::as_ptr(layer) as usize;
    factory
        .create(
            Surface {
                handle,
                size,
                scale_milli,
            },
            Box::new(told.clone()),
        )
        .unwrap()
}

fn attach(layer: &Retained<CAMetalLayer>, size: Size, scale_milli: u32) -> Box<dyn Presenter> {
    attach_telling(layer, size, scale_milli, &Told::default())
}

fn broken(index: u32, keyframe: bool) -> EncodedFrame {
    EncodedFrame {
        epoch: 1,
        frame: index,
        keyframe,
        ltr: false,
        capture_us: 0,
        ready_us: 0,
        data: Bytes::from_static(&[0, 0, 0, 1, 0x40, 0x01, 0xff, 0xff]),
    }
}

fn streaming(candidate: Candidate, frames: u32) -> (Retained<CAMetalLayer>, Box<dyn Presenter>) {
    let layer = CAMetalLayer::new();
    let mut presenter = attach(&layer, Size::new(160, 96), 2000);
    presenter.configure(&params(candidate)).unwrap();
    for (index, sample) in (0..).zip(encode_all(candidate, frames)) {
        presenter.submit(frame(index, sample));
    }
    (layer, presenter)
}

fn full_thumbnail(presenter: &mut Box<dyn Presenter>) -> Vec<u8> {
    let (size, rgba) = decode_png(&presenter.thumbnail(SIZE.w).unwrap());
    assert_eq!(size, SIZE);
    rgba
}

fn source_tile(rect: Rect) -> Vec<u8> {
    pixels::bgra_to_rgba(&source_bgra(0), SIZE.w as usize * 4, rect)
}

#[test]
fn there_is_no_thumbnail_before_the_first_frame() {
    let layer = CAMetalLayer::new();
    let mut presenter = attach(&layer, Size::new(160, 96), 2000);
    assert_eq!(presenter.thumbnail(480), None);
    presenter.configure(&params(LADDER[0])).unwrap();
    assert_eq!(presenter.thumbnail(480), None);
}

#[test]
fn the_thumbnail_is_the_last_frame_scaled_to_the_long_edge() {
    let (_layer, mut presenter) = streaming(LADDER[0], 3);
    let (size, _) = decode_png(&presenter.thumbnail(160).unwrap());
    assert_eq!(size, Size::new(160, 96));
    let rgba = full_thumbnail(&mut presenter);
    let last = bgra_to_rgba(&source_bgra(2 * crate::fixture::SCROLL_PER_FRAME));
    assert!(mean_error(&rgba, &last) < 2.0);
}

#[test]
fn attaching_sizes_the_layer_in_pixels_and_resizing_follows() {
    let (layer, mut presenter) = streaming(LADDER[0], 1);
    presenter.thumbnail(1);
    assert_eq!(
        (layer.drawableSize().width, layer.drawableSize().height),
        (320.0, 192.0)
    );
    assert_eq!(layer.contentsScale(), 2.0);
    assert_eq!(layer.maximumDrawableCount(), DRAWABLES);
    presenter.resize(Size::new(300, 200), 1500);
    presenter.thumbnail(1);
    assert_eq!(
        (layer.drawableSize().width, layer.drawableSize().height),
        (450.0, 300.0)
    );
    assert_eq!(layer.contentsScale(), 1.5);
}

#[test]
fn a_refined_tile_shows_until_its_region_turns_dirty() {
    let candidate = Candidate::new(Codec::Hevc, Chroma::Yuv420, 8);
    let (_layer, mut presenter) = streaming(candidate, 1);
    let tile = Rect::new(64, 64, 128, 64);
    let qoi = refine::encode(tile, &source_tile(tile)).unwrap();
    presenter.refine(RefineTile { rect: tile, qoi });
    let refined = full_thumbnail(&mut presenter);
    assert_eq!(crop(&refined, SIZE.w, tile), source_tile(tile));
    presenter.invalidate(&[Rect::new(64, 64, 16, 16)]);
    let invalidated = full_thumbnail(&mut presenter);
    assert_ne!(crop(&invalidated, SIZE.w, tile), source_tile(tile));
    let untouched = Rect::new(80, 64, 112, 64);
    assert_eq!(crop(&invalidated, SIZE.w, untouched), source_tile(untouched));
}

#[test]
fn a_tile_outside_the_frame_is_ignored() {
    let (_layer, mut presenter) = streaming(LADDER[2], 1);
    let before = full_thumbnail(&mut presenter);
    let tile = Rect::new(256, 128, 256, 256);
    let qoi = refine::encode(tile, &vec![255; 256 * 256 * 4]).unwrap();
    presenter.refine(RefineTile { rect: tile, qoi });
    assert_eq!(full_thumbnail(&mut presenter), before);
}

#[test]
fn stats_measure_the_frames_since_the_last_take() {
    let (_layer, mut presenter) = streaming(LADDER[0], 5);
    presenter.thumbnail(1);
    let stats = presenter.take_stats();
    assert!(stats.decode_us_p50 > 0);
    assert!(stats.frames_shown >= 1);
    assert!(stats.frames_shown + stats.frames_superseded <= 5);
    assert!(stats.decode_backlog_max <= 4);
    assert_eq!(presenter.take_stats(), PresentStats::default());
}

#[test]
fn a_frame_that_fails_after_a_good_keyframe_asks_for_a_keyframe_and_skips_until_it_comes() {
    let layer = CAMetalLayer::new();
    let told = Told::default();
    let mut presenter = attach_telling(&layer, Size::new(160, 96), 2000, &told);
    presenter.configure(&params(LADDER[0])).unwrap();
    let samples = encode_all(LADDER[0], 2);
    presenter.submit(frame(0, samples[0].clone()));
    presenter.submit(broken(1, false));
    presenter.submit(frame(2, samples[1].clone()));
    presenter.thumbnail(1);
    assert_eq!(told.heard(), [None]);
    assert!(presenter.take_stats().frames_shown <= 1);
    presenter.submit(frame(3, samples[0].clone()));
    presenter.submit(frame(4, samples[1].clone()));
    let rgba = full_thumbnail(&mut presenter);
    let last = bgra_to_rgba(&source_bgra(crate::fixture::SCROLL_PER_FRAME));
    let error = mean_error(&rgba, &last);
    assert!(error < 2.0, "{error}");
    assert_eq!(told.heard(), [None]);
}

#[test]
fn a_keyframe_that_cannot_be_decoded_ends_presentation_through_the_sink() {
    let layer = CAMetalLayer::new();
    let told = Told::default();
    let mut presenter = attach_telling(&layer, Size::new(160, 96), 2000, &told);
    presenter.configure(&params(LADDER[0])).unwrap();
    presenter.submit(broken(0, true));
    presenter.thumbnail(1);
    let heard = told.heard();
    assert!(
        matches!(heard.as_slice(), [Some(CallError::Failed(_))]),
        "{heard:?}"
    );
}

#[test]
fn delta_frames_before_the_first_keyframe_are_skipped_without_complaint() {
    let layer = CAMetalLayer::new();
    let told = Told::default();
    let mut presenter = attach_telling(&layer, Size::new(160, 96), 2000, &told);
    presenter.configure(&params(LADDER[0])).unwrap();
    presenter.submit(broken(0, false));
    presenter.submit(broken(1, false));
    assert_eq!(presenter.thumbnail(1), None);
    assert_eq!(told.heard(), []);
}

#[test]
fn configuring_a_new_stream_drops_the_frame_of_the_previous_one() {
    let mailbox = Mailbox::default();
    mailbox.post_image(crate::fixture::code_screen(0), 0);
    mailbox.post(Op::Configure(SIZE, ColorSpace::DisplayP3));
    let inbox = mailbox.take().unwrap();
    assert!(inbox.image.is_none());
    assert_eq!(inbox.ops.len(), 1);
}

#[test]
fn a_newer_decoded_frame_replaces_one_not_yet_presented() {
    let mailbox = Mailbox::default();
    let older = crate::fixture::code_screen(0);
    let newer = crate::fixture::code_screen(6);
    assert!(!mailbox.post_image(older, 1));
    assert!(mailbox.post_image(newer.clone(), 2));
    let (image, decoded_at_us) = mailbox.take().unwrap().image.unwrap();
    assert!(std::ptr::eq(image.buffer(), newer.buffer()));
    assert_eq!(decoded_at_us, 2);
}

#[test]
fn a_closed_mailbox_ends_the_present_loop() {
    let mailbox = Mailbox::default();
    mailbox.post(Op::Invalidate(Vec::new()));
    mailbox.close();
    assert!(mailbox.take().is_none());
}
