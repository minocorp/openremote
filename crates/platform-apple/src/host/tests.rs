use std::time::Duration;

use objc2_core_graphics::CGMainDisplayID;
use openremote_media::{Chroma, Codec, EncodeCap, Size};

use super::*;
use crate::fixture::{RecordingSink, SinkEvent};

const WAIT: Duration = Duration::from_secs(3);

fn cap(codec: Codec, chroma: Chroma, bit_depth: u8, max: Size, max_fps: u32) -> EncodeCap {
    EncodeCap {
        codec,
        chroma,
        bit_depth,
        max,
        max_fps,
        ltr: false,
    }
}

fn caps() -> CodecCaps {
    CodecCaps {
        encode: vec![
            cap(Codec::Hevc, Chroma::Yuv444, 8, Size::new(2560, 1440), 120),
            cap(Codec::Hevc, Chroma::Yuv444, 8, Size::new(5120, 2880), 30),
            cap(Codec::H264, Chroma::Yuv420, 8, Size::new(5120, 2880), 60),
        ],
        decode: Vec::new(),
        probed_with: "Apple M0 / 1A1".to_owned(),
    }
}

fn half_of_main_display() -> (u32, Size) {
    let native = capture::display_pixel_size(CGMainDisplayID()).unwrap();
    let wire = crate::display_ids::wire_id(CGMainDisplayID()).unwrap();
    (wire, Size::new((native.w / 2) & !1, (native.h / 2) & !1))
}

fn request(display: u32, pixel_size: Size) -> StreamRequest {
    StreamRequest {
        epoch: 7,
        display,
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        pixel_size,
        fps: 60,
        bitrate: 10_000_000,
        ltr: false,
    }
}

fn next_frame(events: &mpsc::Receiver<SinkEvent>) -> EncodedFrame {
    loop {
        if let SinkEvent::Frame(frame) = events.recv_timeout(WAIT).unwrap() {
            return frame;
        }
    }
}

fn streaming() -> (ScreenStreamBackend, mpsc::Receiver<SinkEvent>, StreamParams) {
    let (display, size) = half_of_main_display();
    let mut backend = ScreenStreamBackend::with_caps(caps());
    let (sender, events) = mpsc::channel();
    let params = backend
        .start(request(display, size), Box::new(RecordingSink(sender)))
        .unwrap();
    (backend, events, params)
}

#[test]
fn preparing_picks_the_first_capability_that_holds_the_display() {
    let small = prepared_config(&caps(), Size::new(1920, 1080), ColorSpace::Srgb).unwrap();
    assert_eq!(
        (small.codec, small.chroma, small.fps),
        (Codec::Hevc, Chroma::Yuv444, 60)
    );
    let large = prepared_config(&caps(), Size::new(4112, 2658), ColorSpace::DisplayP3).unwrap();
    assert_eq!(
        (large.codec, large.chroma, large.fps, large.color),
        (Codec::Hevc, Chroma::Yuv444, 30, ColorSpace::DisplayP3)
    );
    assert_eq!(
        prepared_config(&caps(), Size::new(6016, 3384), ColorSpace::Srgb),
        None
    );
}

#[test]
fn a_display_that_does_not_exist_cannot_be_prepared() {
    let mut backend = ScreenStreamBackend::with_caps(caps());
    assert_eq!(backend.prepare(0xdead), Err(CallError::NotFound));
}

#[test]
#[ignore = "needs Screen Recording permission and an awake display"]
fn starting_reports_the_chroma_found_in_the_first_keyframe() {
    let (_backend, events, params) = streaming();
    assert_eq!(
        (params.codec, params.chroma, params.bit_depth, params.ltr),
        (Codec::Hevc, Chroma::Yuv444, 8, false)
    );
    assert_eq!(params.pixel_size, half_of_main_display().1);
    let first = next_frame(&events);
    assert_eq!(
        (first.epoch, first.frame, first.keyframe, first.ltr),
        (7, 0, true, false)
    );
    assert!(first.capture_us <= first.ready_us);
    assert_eq!(&first.data[..5], &[0, 0, 0, 1, 0x40]);
}

#[test]
#[ignore = "needs Screen Recording permission and an awake display"]
fn the_first_frame_is_marked_dirty_in_full_before_it_arrives() {
    let (_backend, events, params) = streaming();
    let full = Rect::new(0, 0, params.pixel_size.w, params.pixel_size.h);
    let first_dirty = loop {
        match events.recv_timeout(WAIT).unwrap() {
            SinkEvent::Dirty(frame, rects) => break (frame, rects),
            SinkEvent::Frame(_) => panic!("a frame arrived before its dirty rects"),
            _ => {}
        }
    };
    assert_eq!(first_dirty, (0, vec![full]));
}

#[test]
#[ignore = "needs Screen Recording permission and an awake display"]
fn a_keyframe_request_on_a_still_screen_sends_another_keyframe() {
    let (mut backend, events, _) = streaming();
    next_frame(&events);
    backend.request_keyframe();
    let again = loop {
        let frame = next_frame(&events);
        if frame.keyframe {
            break frame;
        }
    };
    assert!(again.frame >= 1);
}

#[test]
#[ignore = "needs Screen Recording permission and an awake display"]
fn captured_tiles_decode_to_the_requested_rects() {
    let (mut backend, events, _) = streaming();
    let first = next_frame(&events);
    let rects = [Rect::new(0, 0, 256, 256), Rect::new(256, 0, 100, 40)];
    backend.capture_tiles(&rects);
    let (frame, tiles) = loop {
        if let SinkEvent::Tiles(frame, tiles) = events.recv_timeout(WAIT).unwrap() {
            break (frame, tiles);
        }
    };
    assert!(frame >= first.frame);
    assert_eq!(
        tiles.iter().map(|tile| tile.rect).collect::<Vec<_>>(),
        rects.to_vec()
    );
    for tile in tiles {
        let rgba = refine::decode(tile.rect, &tile.qoi).unwrap();
        assert_eq!(rgba.len(), tile.rect.w as usize * tile.rect.h as usize * 4);
    }
}

#[test]
#[ignore = "needs Screen Recording permission and an awake display"]
fn a_prepared_display_starts_without_reopening() {
    let (display, _) = half_of_main_display();
    let mut backend = ScreenStreamBackend::with_caps(caps());
    backend.prepare(display).unwrap();
    let prepared = backend.session.as_ref().unwrap().config;
    let native = capture::display_pixel_size(CGMainDisplayID()).unwrap();
    assert_eq!(prepared.size, native);
    let (sender, events) = mpsc::channel();
    let wanted = StreamRequest {
        fps: prepared.fps,
        ..request(display, native)
    };
    let params = backend.start(wanted, Box::new(RecordingSink(sender))).unwrap();
    assert_eq!(params.pixel_size, native);
    assert!(next_frame(&events).keyframe);
    backend.stop();
    assert!(backend.session.is_none());
}

#[test]
#[ignore = "needs Screen Recording permission and an awake display"]
fn the_cursor_is_reported_while_streaming() {
    let (_backend, events, _) = streaming();
    let mut shape = false;
    let mut position = false;
    while !(shape && position) {
        match events.recv_timeout(WAIT).unwrap() {
            SinkEvent::Shape(cursor) => shape = !cursor.png.is_empty(),
            SinkEvent::Position(_) => position = true,
            _ => {}
        }
    }
}

#[test]
fn losing_the_capture_is_reported_once_and_fails_a_pending_start() {
    let config = EncoderConfig {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv420,
        bit_depth: 8,
        size: Size::new(320, 192),
        fps: 60,
        bitrate: 1_000_000,
        color: ColorSpace::Srgb,
    };
    let driver = Driver::spawn(config).unwrap();
    let (sender, events) = mpsc::channel();
    let (reply, started) = mpsc::channel();
    driver.send(Message::Start {
        epoch: 1,
        sink: Arc::new(RecordingSink(sender)),
        reply,
    });
    driver.send(Message::CaptureStopped);
    driver.send(Message::CaptureStopped);
    assert!(started.recv_timeout(WAIT).unwrap().is_err());
    assert!(matches!(
        events.recv_timeout(WAIT).unwrap(),
        SinkEvent::Failed(BackendFailure::CaptureLost)
    ));
    driver.send(Message::Quit);
    assert!(events.recv_timeout(WAIT).is_err());
}
