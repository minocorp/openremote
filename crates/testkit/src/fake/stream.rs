use std::fmt;
use std::sync::Arc;

use openremote_media::{
    BackendFailure, CallError, Chroma, Codec, CodecCaps, ColorSpace, CursorPosition, CursorShape, DecodeCap,
    EncodeCap, EncodedFrame, Rect, RefineTile, Size, StreamBackend, StreamParams, StreamRequest, StreamSink,
    refine,
};
use parking_lot::Mutex;

use super::stamp::FrameStamp;

const KEYFRAME_SCALE: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamCall {
    Prepare(u32),
    Start(StreamRequest),
    Stop,
    SetBitrate(u32),
    SetFps(u32),
    HoldEncoding(bool),
    RequestKeyframe,
    ReferenceLtr(u32),
    CaptureTiles(Vec<Rect>),
}

#[derive(Clone, Default)]
pub struct FakeStream {
    shared: Arc<Mutex<Shared>>,
}

struct Shared {
    caps: CodecCaps,
    open_error: Option<CallError>,
    damage: Option<Vec<Rect>>,
    still: bool,
    calls: Vec<StreamCall>,
    session: Option<Session>,
}

struct Session {
    sink: Arc<dyn StreamSink>,
    request: StreamRequest,
    next_frame: u32,
    last_frame: Option<u32>,
    next_capture_us: Option<u64>,
    held: bool,
    held_capture_us: Option<u64>,
    keyframe_due: bool,
    tiles_due: Vec<Rect>,
}

enum Output {
    Dirty(u32, Vec<Rect>),
    Frame(EncodedFrame),
    Tiles(u32, Vec<RefineTile>),
}

impl FakeStream {
    pub fn calls(&self) -> Vec<StreamCall> {
        self.shared.lock().calls.clone()
    }

    pub fn is_streaming(&self) -> bool {
        self.shared.lock().session.is_some()
    }

    pub fn set_caps(&self, caps: CodecCaps) {
        self.shared.lock().caps = caps;
    }

    pub fn set_open_error(&self, error: Option<CallError>) {
        self.shared.lock().open_error = error;
    }

    pub fn set_damage(&self, damage: Option<Vec<Rect>>) {
        self.shared.lock().damage = damage;
    }

    pub fn set_still(&self, still: bool) {
        self.shared.lock().still = still;
    }

    pub fn tick(&self, now_us: u64) {
        let Some((sink, outputs)) = self.shared.lock().advance(now_us) else {
            return;
        };
        for output in outputs {
            output.deliver(sink.as_ref());
        }
    }

    pub fn fail(&self, failure: BackendFailure) {
        let session = self.shared.lock().session.take();
        if let Some(session) = session {
            session.sink.failed(failure);
        }
    }

    pub fn move_cursor(&self, position: CursorPosition) {
        if let Some(sink) = self.sink() {
            sink.cursor_position(position);
        }
    }

    pub fn change_cursor(&self, shape: CursorShape) {
        if let Some(sink) = self.sink() {
            sink.cursor_shape(shape);
        }
    }

    fn sink(&self) -> Option<Arc<dyn StreamSink>> {
        self.shared
            .lock()
            .session
            .as_ref()
            .map(|session| Arc::clone(&session.sink))
    }

    fn command(&self, call: StreamCall, apply: impl FnOnce(&mut Session)) {
        let mut shared = self.shared.lock();
        shared.calls.push(call);
        if let Some(session) = shared.session.as_mut() {
            apply(session);
        }
    }
}

impl fmt::Debug for FakeStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeStream")
            .field("streaming", &self.is_streaming())
            .finish_non_exhaustive()
    }
}

impl StreamBackend for FakeStream {
    fn caps(&self) -> CodecCaps {
        self.shared.lock().caps.clone()
    }

    fn prepare(&mut self, display: u32) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(StreamCall::Prepare(display));
        shared.open()
    }

    fn start(
        &mut self,
        request: StreamRequest,
        sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(StreamCall::Start(request));
        shared.open()?;
        shared.session = Some(Session::new(request, Arc::from(sink)));
        Ok(params_for(request))
    }

    fn stop(&mut self) {
        let mut shared = self.shared.lock();
        shared.calls.push(StreamCall::Stop);
        shared.session = None;
    }

    fn set_bitrate(&mut self, bps: u32) {
        self.command(StreamCall::SetBitrate(bps), |session| {
            session.request.bitrate = bps;
        });
    }

    fn set_fps(&mut self, fps: u32) {
        self.command(StreamCall::SetFps(fps), |session| session.request.fps = fps);
    }

    fn hold_encoding(&mut self, on: bool) {
        self.command(StreamCall::HoldEncoding(on), |session| session.held = on);
    }

    fn request_keyframe(&mut self) {
        self.command(StreamCall::RequestKeyframe, |session| session.keyframe_due = true);
    }

    fn reference_ltr(&mut self, frame: u32) {
        self.command(StreamCall::ReferenceLtr(frame), |_| {});
    }

    fn capture_tiles(&mut self, rects: &[Rect]) {
        self.command(StreamCall::CaptureTiles(rects.to_vec()), |session| {
            session.tiles_due.extend_from_slice(rects);
        });
    }
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            caps: fake_caps(),
            open_error: None,
            damage: None,
            still: false,
            calls: Vec::new(),
            session: None,
        }
    }
}

impl Shared {
    fn open(&self) -> Result<(), CallError> {
        self.open_error.clone().map_or(Ok(()), Err)
    }

    fn advance(&mut self, now_us: u64) -> Option<(Arc<dyn StreamSink>, Vec<Output>)> {
        let session = self.session.as_mut()?;
        let outputs = session.advance(now_us, self.damage.as_deref(), self.still);
        Some((Arc::clone(&session.sink), outputs))
    }
}

impl Session {
    fn new(request: StreamRequest, sink: Arc<dyn StreamSink>) -> Self {
        Self {
            sink,
            request,
            next_frame: 0,
            last_frame: None,
            next_capture_us: None,
            held: false,
            held_capture_us: None,
            keyframe_due: true,
            tiles_due: Vec::new(),
        }
    }

    fn advance(&mut self, now_us: u64, damage: Option<&[Rect]>, still: bool) -> Vec<Output> {
        let mut outputs = self.captured_tiles();
        if !self.held
            && let Some(capture_us) = self.held_capture_us.take()
        {
            self.encode(capture_us, now_us, damage, &mut outputs);
        }
        if still {
            self.next_capture_us = None;
            return outputs;
        }
        let mut capture_us = self.next_capture_us.unwrap_or(now_us);
        while capture_us <= now_us {
            if self.held {
                self.held_capture_us = Some(capture_us);
            } else {
                self.encode(capture_us, capture_us, damage, &mut outputs);
            }
            capture_us += self.interval_us();
        }
        self.next_capture_us = Some(capture_us);
        outputs
    }

    fn captured_tiles(&mut self) -> Vec<Output> {
        if self.tiles_due.is_empty() {
            return Vec::new();
        }
        let frame = self.last_frame.unwrap_or(0);
        let tiles = std::mem::take(&mut self.tiles_due)
            .into_iter()
            .filter_map(|rect| tile(rect, frame))
            .collect();
        vec![Output::Tiles(frame, tiles)]
    }

    fn encode(&mut self, capture_us: u64, ready_us: u64, damage: Option<&[Rect]>, outputs: &mut Vec<Output>) {
        let frame = self.next_frame;
        self.next_frame = frame.wrapping_add(1);
        self.last_frame = Some(frame);
        let keyframe = std::mem::take(&mut self.keyframe_due);
        let epoch = self.request.epoch;
        let size = self.request.pixel_size;
        let rects = damage.map_or_else(|| vec![Rect::new(0, 0, size.w, size.h)], <[Rect]>::to_vec);
        let data = FrameStamp {
            epoch,
            frame,
            keyframe,
        }
        .payload(self.frame_len(keyframe));
        outputs.push(Output::Dirty(frame, rects));
        outputs.push(Output::Frame(EncodedFrame {
            epoch,
            frame,
            keyframe,
            ltr: false,
            capture_us,
            ready_us,
            data,
        }));
    }

    fn frame_len(&self, keyframe: bool) -> usize {
        let per_frame = u64::from(self.request.bitrate) / 8 / u64::from(self.request.fps.max(1));
        let len = if keyframe {
            per_frame.saturating_mul(KEYFRAME_SCALE)
        } else {
            per_frame
        };
        usize::try_from(len).unwrap_or(usize::MAX)
    }

    fn interval_us(&self) -> u64 {
        1_000_000 / u64::from(self.request.fps.max(1))
    }
}

impl Output {
    fn deliver(self, sink: &dyn StreamSink) {
        match self {
            Self::Dirty(frame, rects) => sink.dirty(frame, &rects),
            Self::Frame(frame) => sink.frame(frame),
            Self::Tiles(frame, tiles) => sink.tiles(frame, tiles),
        }
    }
}

fn tile(rect: Rect, frame: u32) -> Option<RefineTile> {
    let qoi = refine::encode(rect, &screen_pixels(rect, frame)).ok()?;
    Some(RefineTile { rect, qoi })
}

fn screen_pixels(rect: Rect, frame: u32) -> Vec<u8> {
    let blue = frame.to_le_bytes()[0];
    (rect.y..rect.bottom())
        .flat_map(|y| {
            (rect.x..rect.right()).flat_map(move |x| [x.to_le_bytes()[0], y.to_le_bytes()[0], blue, u8::MAX])
        })
        .collect()
}

const fn params_for(request: StreamRequest) -> StreamParams {
    StreamParams {
        codec: request.codec,
        chroma: request.chroma,
        bit_depth: request.bit_depth,
        pixel_size: request.pixel_size,
        fps: request.fps,
        color: ColorSpace::Srgb,
        ltr: request.ltr,
    }
}

fn fake_caps() -> CodecCaps {
    let max = Size::new(3_840, 2_160);
    let formats = [(Codec::Hevc, Chroma::Yuv444), (Codec::H264, Chroma::Yuv420)];
    CodecCaps {
        encode: formats
            .iter()
            .map(|&(codec, chroma)| EncodeCap {
                codec,
                chroma,
                bit_depth: 8,
                max,
                max_fps: 60,
                ltr: false,
            })
            .collect(),
        decode: formats
            .iter()
            .map(|&(codec, chroma)| DecodeCap {
                codec,
                chroma,
                bit_depth: 8,
                max,
            })
            .collect(),
        probed_with: "fake encoder".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use openremote_media::Point;

    use super::*;
    use crate::fake::witness::{Seen, Witness};

    const SIZE: Size = Size::new(640, 400);

    fn request(epoch: u16) -> StreamRequest {
        StreamRequest {
            epoch,
            display: 1,
            codec: Codec::Hevc,
            chroma: Chroma::Yuv444,
            bit_depth: 8,
            pixel_size: SIZE,
            fps: 60,
            bitrate: 4_800_000,
            ltr: false,
        }
    }

    fn started(epoch: u16) -> (FakeStream, Witness) {
        let mut stream = FakeStream::default();
        let witness = Witness::default();
        stream.start(request(epoch), witness.boxed()).unwrap();
        (stream, witness)
    }

    fn stamps(frames: &[EncodedFrame]) -> Vec<FrameStamp> {
        frames
            .iter()
            .map(|frame| FrameStamp::read(&frame.data).unwrap())
            .collect()
    }

    #[test]
    fn starting_reports_the_requested_stream_in_srgb() {
        let params = FakeStream::default()
            .start(request(1), Witness::default().boxed())
            .unwrap();
        assert_eq!(
            (params.codec, params.chroma, params.pixel_size, params.fps),
            (Codec::Hevc, Chroma::Yuv444, SIZE, 60)
        );
        assert_eq!(params.color, ColorSpace::Srgb);
    }

    #[test]
    fn ticking_emits_frames_at_the_requested_fps_stamped_with_epoch_and_number() {
        let (stream, witness) = started(4);
        stream.tick(100_000);
        stream.tick(200_000);
        let frames = witness.frames();
        let captures: Vec<u64> = frames.iter().map(|frame| frame.capture_us).collect();
        assert_eq!(
            captures,
            (0..7).map(|index| 100_000 + index * 16_666).collect::<Vec<_>>()
        );
        let expected: Vec<FrameStamp> = (0..7)
            .map(|frame| FrameStamp {
                epoch: 4,
                frame,
                keyframe: frame == 0,
            })
            .collect();
        assert_eq!(stamps(&frames), expected);
        assert!(
            frames
                .iter()
                .all(|frame| frame.ready_us == frame.capture_us && frame.epoch == 4)
        );
    }

    #[test]
    fn only_the_first_frame_is_a_keyframe_until_another_is_requested() {
        let (mut stream, witness) = started(1);
        stream.tick(0);
        stream.tick(16_666);
        stream.request_keyframe();
        stream.tick(33_332);
        let keyframes: Vec<bool> = witness.frames().iter().map(|frame| frame.keyframe).collect();
        assert_eq!(keyframes, vec![true, false, true]);
    }

    #[test]
    fn frame_sizes_follow_the_bitrate_and_keyframes_are_larger() {
        let (mut stream, witness) = started(1);
        stream.tick(0);
        stream.tick(16_666);
        stream.set_bitrate(2_400_000);
        stream.tick(33_332);
        let sizes: Vec<usize> = witness.frames().iter().map(|frame| frame.data.len()).collect();
        assert_eq!(sizes, vec![100_000, 10_000, 5_000]);
    }

    #[test]
    fn holding_encoding_keeps_only_the_newest_capture_and_encodes_it_on_release() {
        let (mut stream, witness) = started(1);
        stream.tick(0);
        stream.hold_encoding(true);
        stream.tick(100_000);
        assert_eq!(witness.frames().len(), 1);
        stream.hold_encoding(false);
        stream.tick(105_000);
        let released = witness.frames();
        assert_eq!(released.len(), 1);
        assert_eq!(
            (released[0].frame, released[0].capture_us, released[0].ready_us),
            (1, 99_996, 105_000)
        );
    }

    #[test]
    fn changing_fps_changes_the_capture_interval_but_not_the_epoch() {
        let (mut stream, witness) = started(2);
        stream.tick(0);
        stream.set_fps(30);
        stream.tick(100_000);
        let frames = witness.frames();
        let captures: Vec<u64> = frames.iter().map(|frame| frame.capture_us).collect();
        assert_eq!(captures, vec![0, 16_666, 49_999, 83_332]);
        assert!(frames.iter().all(|frame| frame.epoch == 2));
    }

    #[test]
    fn dirty_rects_cover_the_whole_frame_unless_damage_is_scripted() {
        let (stream, witness) = started(1);
        stream.tick(0);
        assert_eq!(
            witness.take()[0],
            Seen::Dirty(0, vec![Rect::new(0, 0, SIZE.w, SIZE.h)])
        );
        stream.set_damage(Some(vec![Rect::new(10, 10, 20, 20)]));
        stream.tick(16_666);
        assert_eq!(witness.take()[0], Seen::Dirty(1, vec![Rect::new(10, 10, 20, 20)]));
    }

    #[test]
    fn a_still_screen_captures_nothing_until_it_changes_again() {
        let (stream, witness) = started(1);
        stream.tick(0);
        stream.set_still(true);
        stream.tick(500_000);
        assert_eq!(witness.frames().len(), 1);
        stream.set_still(false);
        stream.tick(600_000);
        let frames = witness.frames();
        assert_eq!(
            frames
                .iter()
                .map(|frame| (frame.frame, frame.capture_us))
                .collect::<Vec<_>>(),
            vec![(1, 600_000)]
        );
    }

    #[test]
    fn captured_tiles_are_qoi_pixels_of_the_last_frame() {
        let (mut stream, witness) = started(1);
        stream.tick(0);
        witness.take();
        let rects = [Rect::new(0, 0, 256, 256), Rect::new(256, 0, 128, 64)];
        stream.capture_tiles(&rects);
        stream.tick(1);
        let seen = witness.take();
        let [Seen::Tiles(0, tiles)] = seen.as_slice() else {
            panic!("expected one batch of tiles for frame 0");
        };
        assert_eq!(tiles.iter().map(|tile| tile.rect).collect::<Vec<_>>(), rects);
        for tile in tiles {
            assert_eq!(
                refine::decode(tile.rect, &tile.qoi).unwrap(),
                screen_pixels(tile.rect, 0)
            );
        }
    }

    #[test]
    fn a_failure_reaches_the_sink_and_stops_the_stream() {
        let (stream, witness) = started(1);
        stream.tick(0);
        witness.take();
        stream.fail(BackendFailure::EncoderLost);
        stream.tick(100_000);
        assert_eq!(witness.take(), vec![Seen::Failed(BackendFailure::EncoderLost)]);
        assert!(!stream.is_streaming());
    }

    #[test]
    fn an_open_error_fails_prepare_and_start() {
        let mut stream = FakeStream::default();
        stream.set_open_error(Some(CallError::PermissionDenied));
        assert_eq!(stream.prepare(1), Err(CallError::PermissionDenied));
        assert_eq!(
            stream.start(request(1), Witness::default().boxed()),
            Err(CallError::PermissionDenied)
        );
        assert!(!stream.is_streaming());
    }

    #[test]
    fn a_new_epoch_restarts_numbering_with_a_keyframe() {
        let (mut stream, witness) = started(1);
        stream.tick(0);
        stream.tick(16_666);
        stream.stop();
        stream.tick(33_332);
        stream.start(request(2), witness.boxed()).unwrap();
        stream.tick(50_000);
        let expected = [(1, 0, true), (1, 1, false), (2, 0, true)];
        let seen: Vec<(u16, u32, bool)> = stamps(&witness.frames())
            .iter()
            .map(|s| (s.epoch, s.frame, s.keyframe))
            .collect();
        assert_eq!(seen, expected);
    }

    #[test]
    fn cursor_updates_pass_straight_to_the_sink() {
        let (stream, witness) = started(1);
        let position = CursorPosition {
            display: 1,
            x: 100,
            y: 200,
            visible: true,
        };
        let shape = CursorShape {
            id: 9,
            png: Bytes::new(),
            hotspot: Point { x: 1, y: 1 },
            scale_milli: 2_000,
        };
        stream.move_cursor(position);
        stream.change_cursor(shape.clone());
        assert_eq!(
            witness.take(),
            vec![Seen::CursorPosition(position), Seen::CursorShape(shape)]
        );
    }

    #[test]
    fn every_command_is_recorded_in_order() {
        let mut stream = FakeStream::default();
        stream.prepare(1).unwrap();
        stream.start(request(1), Witness::default().boxed()).unwrap();
        stream.set_bitrate(1_000_000);
        stream.set_fps(30);
        stream.hold_encoding(true);
        stream.request_keyframe();
        stream.reference_ltr(12);
        stream.capture_tiles(&[Rect::new(0, 0, 8, 8)]);
        stream.stop();
        assert_eq!(
            stream.calls(),
            vec![
                StreamCall::Prepare(1),
                StreamCall::Start(request(1)),
                StreamCall::SetBitrate(1_000_000),
                StreamCall::SetFps(30),
                StreamCall::HoldEncoding(true),
                StreamCall::RequestKeyframe,
                StreamCall::ReferenceLtr(12),
                StreamCall::CaptureTiles(vec![Rect::new(0, 0, 8, 8)]),
                StreamCall::Stop,
            ]
        );
    }

    #[test]
    fn scripted_caps_replace_the_default_fake_encoder() {
        let stream = FakeStream::default();
        assert_eq!(stream.caps().probed_with, "fake encoder");
        stream.set_caps(CodecCaps::default());
        assert_eq!(StreamBackend::caps(&stream), CodecCaps::default());
    }
}
