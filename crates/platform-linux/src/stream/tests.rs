use std::sync::Mutex;

use openremote_media::{Chroma, Codec, ColorSpace, EncodeCap, Point};

use super::*;
use crate::{
    capture::{CaptureEvents, Captured},
    encode::Encoded,
    frame::{Memory, XRGB8888},
};

const DISPLAY: u32 = 7;
const SIZE: Size = Size::new(4, 2);
const WAIT: Duration = Duration::from_secs(10);
const FORMAT: SpsFormat = SpsFormat {
    chroma: Chroma::Yuv444,
    bit_depth: 8,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Frame {
        epoch: u16,
        frame: u32,
        keyframe: bool,
        capture_us: u64,
    },
    Dirty(u32, Vec<Rect>),
    Shape(u64),
    Position(CursorPosition),
    Tiles(u32, Vec<Rect>),
    Failed(BackendFailure),
}

struct RecordingSink(mpsc::Sender<Seen>);

impl StreamSink for RecordingSink {
    fn frame(&self, frame: EncodedFrame) {
        let _ = self.0.send(Seen::Frame {
            epoch: frame.epoch,
            frame: frame.frame,
            keyframe: frame.keyframe,
            capture_us: frame.capture_us,
        });
    }

    fn dirty(&self, frame: u32, rects: &[Rect]) {
        let _ = self.0.send(Seen::Dirty(frame, rects.to_vec()));
    }

    fn cursor_shape(&self, shape: CursorShape) {
        let _ = self.0.send(Seen::Shape(shape.id));
    }

    fn cursor_position(&self, position: CursorPosition) {
        let _ = self.0.send(Seen::Position(position));
    }

    fn tiles(&self, frame: u32, tiles: Vec<RefineTile>) {
        let _ = self
            .0
            .send(Seen::Tiles(frame, tiles.iter().map(|tile| tile.rect).collect()));
    }

    fn failed(&self, failure: BackendFailure) {
        let _ = self.0.send(Seen::Failed(failure));
    }
}

#[derive(Clone, Default)]
struct Feed(Arc<Mutex<Option<CaptureEvents>>>);

impl Feed {
    fn send(&self, event: CaptureEvent) {
        let events = self.0.lock().unwrap().clone().unwrap();
        events(event);
    }

    fn frame(&self, at_us: u64, dirty: &[Rect]) {
        self.send(CaptureEvent::Frame(Captured {
            pixels: Arc::new(pixels()),
            at_us,
            dirty: dirty.to_vec(),
        }));
    }
}

struct FakeSource(Feed);

struct FakeCapture;

impl Capture for FakeCapture {
    fn set_fps(&mut self, _fps: u32) {}
}

impl CaptureSource for FakeSource {
    fn screen(&self, display: u32) -> Option<Screen> {
        (display == DISPLAY).then_some(Screen {
            size: SIZE,
            color: ColorSpace::Srgb,
        })
    }

    fn start(
        &mut self,
        _display: u32,
        _fps: u32,
        events: CaptureEvents,
    ) -> Result<Box<dyn Capture>, LinuxError> {
        *self.0.0.lock().unwrap() = Some(events);
        Ok(Box::new(FakeCapture))
    }
}

struct FakeEncoder {
    fails: bool,
}

impl VideoEncoder for FakeEncoder {
    fn format(&self) -> SpsFormat {
        FORMAT
    }

    fn encode(&mut self, _pixels: &Pixels, keyframe: bool) -> Result<Encoded, LinuxError> {
        if self.fails {
            return Err(LinuxError::Unavailable("fake encoder"));
        }
        Ok(Encoded {
            data: vec![0, 0, 0, 1],
            keyframe,
        })
    }

    fn set_bitrate(&mut self, _bps: u32) -> Result<(), LinuxError> {
        Ok(())
    }

    fn set_fps(&mut self, _fps: u32) -> Result<(), LinuxError> {
        Ok(())
    }

    fn read_rgba(&mut self, _pixels: &Pixels, _rect: Rect) -> Result<Vec<u8>, LinuxError> {
        Err(LinuxError::Unavailable("fake readback"))
    }
}

const WORKING_ENCODER: EncoderOpener = |_| Ok(Box::new(FakeEncoder { fails: false }));
const FAILING_ENCODER: EncoderOpener = |_| Ok(Box::new(FakeEncoder { fails: true }));

fn pixels() -> Pixels {
    Pixels::Memory(Memory {
        size: SIZE,
        fourcc: XRGB8888,
        stride: 16,
        data: vec![128; 32],
    })
}

fn caps() -> CodecCaps {
    CodecCaps {
        encode: vec![EncodeCap {
            codec: Codec::Hevc,
            chroma: Chroma::Yuv420,
            bit_depth: 8,
            max: Size::new(4096, 2304),
            max_fps: 60,
            ltr: false,
        }],
        ..CodecCaps::default()
    }
}

fn request() -> StreamRequest {
    StreamRequest {
        epoch: 3,
        display: DISPLAY,
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        pixel_size: SIZE,
        fps: 30,
        bitrate: 1_000_000,
        ltr: false,
    }
}

fn backend(opener: EncoderOpener) -> (CaptureStreamBackend, Feed) {
    let feed = Feed::default();
    let backend = CaptureStreamBackend::with_encoder(Box::new(FakeSource(feed.clone())), caps(), opener);
    (backend, feed)
}

fn start(backend: &mut CaptureStreamBackend) -> (StreamParams, mpsc::Receiver<Seen>) {
    start_with(backend, request())
}

fn start_with(
    backend: &mut CaptureStreamBackend,
    request: StreamRequest,
) -> (StreamParams, mpsc::Receiver<Seen>) {
    let (sender, seen) = mpsc::channel();
    let params = backend.start(request, Box::new(RecordingSink(sender))).unwrap();
    (params, seen)
}

fn next(seen: &mpsc::Receiver<Seen>) -> Seen {
    seen.recv_timeout(WAIT).unwrap()
}

#[test]
fn stream_parameters_report_the_chroma_found_in_the_encoders_own_output() {
    let (mut backend, _feed) = backend(WORKING_ENCODER);
    let (params, _seen) = start(&mut backend);
    assert_eq!(params.chroma, Chroma::Yuv444);
    assert_eq!(params.pixel_size, SIZE);
    assert_eq!(params.fps, 30);
    assert!(!params.ltr);
}

#[test]
fn captures_become_numbered_frames_followed_by_their_dirty_rects() {
    let (mut backend, feed) = backend(WORKING_ENCODER);
    let (_params, seen) = start(&mut backend);
    feed.frame(1_000, &[]);
    assert_eq!(
        next(&seen),
        Seen::Frame {
            epoch: 3,
            frame: 0,
            keyframe: true,
            capture_us: 1_000
        }
    );
    assert_eq!(next(&seen), Seen::Dirty(0, vec![Rect::new(0, 0, 4, 2)]));
    feed.frame(2_000, &[Rect::new(1, 1, 1, 1)]);
    assert_eq!(
        next(&seen),
        Seen::Frame {
            epoch: 3,
            frame: 1,
            keyframe: false,
            capture_us: 2_000
        }
    );
    assert_eq!(next(&seen), Seen::Dirty(1, vec![Rect::new(1, 1, 1, 1)]));
}

#[test]
fn a_keyframe_request_on_a_still_screen_reencodes_the_last_capture() {
    let (mut backend, feed) = backend(WORKING_ENCODER);
    let (_params, seen) = start(&mut backend);
    feed.frame(1_000, &[]);
    next(&seen);
    next(&seen);
    backend.request_keyframe();
    assert_eq!(
        next(&seen),
        Seen::Frame {
            epoch: 3,
            frame: 1,
            keyframe: true,
            capture_us: 1_000
        }
    );
}

#[test]
fn a_lost_capture_is_reported_once() {
    let (mut backend, feed) = backend(WORKING_ENCODER);
    let (_params, seen) = start(&mut backend);
    feed.send(CaptureEvent::Stopped);
    feed.send(CaptureEvent::Stopped);
    assert_eq!(next(&seen), Seen::Failed(BackendFailure::CaptureLost));
    backend.stop();
    assert!(seen.recv_timeout(WAIT).is_err());
}

#[test]
fn encoder_errors_are_reported_as_a_lost_encoder() {
    let (mut backend, feed) = backend(FAILING_ENCODER);
    let (_params, seen) = start(&mut backend);
    feed.frame(1_000, &[]);
    assert_eq!(next(&seen), Seen::Failed(BackendFailure::EncoderLost));
}

#[test]
fn the_cursor_seen_while_prepared_is_replayed_when_streaming_starts() {
    let (mut backend, feed) = backend(WORKING_ENCODER);
    backend.prepare(DISPLAY).unwrap();
    feed.send(CaptureEvent::CursorShape(CursorShape {
        id: 9,
        png: Bytes::from_static(b"png"),
        hotspot: Point { x: 0, y: 0 },
        scale_milli: 1000,
    }));
    feed.send(CaptureEvent::CursorMoved {
        x: 3,
        y: 1,
        visible: true,
    });
    let prepared = StreamRequest {
        chroma: Chroma::Yuv420,
        ..request()
    };
    let (_params, seen) = start_with(&mut backend, prepared);
    assert_eq!(next(&seen), Seen::Shape(9));
    assert_eq!(
        next(&seen),
        Seen::Position(CursorPosition {
            display: DISPLAY,
            x: 65535,
            y: 65535,
            visible: true
        })
    );
}

#[test]
fn refine_tiles_come_from_the_last_encoded_frame() {
    let (mut backend, feed) = backend(WORKING_ENCODER);
    let (_params, seen) = start(&mut backend);
    feed.frame(1_000, &[]);
    next(&seen);
    next(&seen);
    backend.capture_tiles(&[Rect::new(0, 0, 2, 2), Rect::new(3, 1, 5, 5)]);
    assert_eq!(
        next(&seen),
        Seen::Tiles(0, vec![Rect::new(0, 0, 2, 2), Rect::new(3, 1, 1, 1)])
    );
}

#[test]
fn unknown_displays_are_not_found() {
    let (mut backend, _feed) = backend(WORKING_ENCODER);
    assert_eq!(backend.prepare(1), Err(CallError::NotFound));
    let (sender, _seen) = mpsc::channel();
    let request = StreamRequest {
        display: 1,
        ..request()
    };
    assert_eq!(
        backend.start(request, Box::new(RecordingSink(sender))).err(),
        Some(CallError::NotFound)
    );
}

#[test]
fn preparing_without_a_fitting_encoder_is_unsupported() {
    let feed = Feed::default();
    let mut backend =
        CaptureStreamBackend::with_encoder(Box::new(FakeSource(feed)), CodecCaps::default(), WORKING_ENCODER);
    assert_eq!(backend.prepare(DISPLAY), Err(CallError::Unsupported));
}
