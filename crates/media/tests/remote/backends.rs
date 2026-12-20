use std::path::PathBuf;

use openremote_media::{
    Arrangement, AudioBackend, AudioSink, BackendFailure, Bytes, CallError, Chroma, ClipboardBackend,
    ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink, Codec, CodecCaps, ColorSpace,
    CursorPosition, CursorShape, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink, EncodeCap,
    EncodedFrame, HostCondition, HostInput, IndicatorInfo, InputBackend, InputPolicy, MouseButton,
    PermissionKind, Point, PointerAt, Rect, RefineTile, RepeatPolicy, Role, Size, StreamBackend,
    StreamParams, StreamRequest, StreamSink, SystemBackend, SystemSink, SystemState, audio_backend_remote,
    clipboard_backend_remote, display_backend_remote, input_backend_remote, stream_backend_remote,
    system_backend_remote,
};

use crate::harness::{Pair, Recorder, recorder};

fn caps() -> CodecCaps {
    CodecCaps {
        encode: vec![EncodeCap {
            codec: Codec::Hevc,
            chroma: Chroma::Yuv444,
            bit_depth: 8,
            max: Size::new(3840, 2160),
            max_fps: 60,
            ltr: true,
        }],
        decode: Vec::new(),
        probed_with: "Fake GPU 1.0".to_owned(),
    }
}

fn stream_request() -> StreamRequest {
    StreamRequest {
        epoch: 3,
        display: 1,
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        pixel_size: Size::new(1920, 1080),
        fps: 60,
        bitrate: 20_000_000,
        ltr: false,
    }
}

fn stream_params() -> StreamParams {
    StreamParams {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        pixel_size: Size::new(1920, 1080),
        fps: 60,
        color: ColorSpace::DisplayP3,
        ltr: false,
    }
}

fn encoded_frame() -> EncodedFrame {
    EncodedFrame {
        epoch: 3,
        frame: 1,
        keyframe: true,
        ltr: false,
        capture_us: 1_000,
        ready_us: 1_500,
        data: Bytes::from_static(&[0, 0, 0, 1, 0x40, 0x01]),
    }
}

fn cursor_shape() -> CursorShape {
    CursorShape {
        id: 9,
        png: Bytes::from_static(b"png"),
        hotspot: Point { x: 1, y: 2 },
        scale_milli: 2_000,
    }
}

fn cursor_position() -> CursorPosition {
    CursorPosition {
        display: 1,
        x: 100,
        y: 200,
        visible: true,
    }
}

fn refine_tiles() -> Vec<RefineTile> {
    vec![RefineTile {
        rect: Rect::new(0, 0, 8, 8),
        qoi: Bytes::from_static(b"qoif"),
    }]
}

fn display_info() -> DisplayInfo {
    DisplayInfo {
        id: 1,
        name: "Studio Display".to_owned(),
        pixel_size: Size::new(5120, 2880),
        logical_size: Size::new(2560, 1440),
        scale_milli: 2_000,
        refresh_millihz: 60_000,
        origin: Point { x: 0, y: 0 },
        is_primary: true,
        is_virtual: false,
    }
}

fn display_mode() -> DisplayMode {
    DisplayMode {
        pixel_size: Size::new(2560, 1600),
        scale_milli: 2_000,
        refresh_millihz: 60_000,
    }
}

fn system_state() -> SystemState {
    SystemState {
        conditions: vec![HostCondition::LockedUnviewable],
        missing_permissions: vec![PermissionKind::Input],
        secure_desktop: true,
    }
}

fn input_policy() -> InputPolicy {
    InputPolicy {
        repeat: RepeatPolicy::HostGenerates {
            delay_ms: 500,
            interval_ms: 33,
        },
        paste_shortcut: vec![0xE3, 0x19],
    }
}

fn pointer() -> PointerAt {
    PointerAt {
        display: 1,
        x: 32_768,
        y: 16_384,
    }
}

struct Heard(Recorder);

impl StreamSink for Heard {
    fn frame(&self, frame: EncodedFrame) {
        self.0.record(format!("frame {frame:?}"));
    }

    fn dirty(&self, frame: u32, rects: &[Rect]) {
        self.0.record(format!("dirty {frame} {rects:?}"));
    }

    fn cursor_shape(&self, shape: CursorShape) {
        self.0.record(format!("cursor_shape {shape:?}"));
    }

    fn cursor_position(&self, position: CursorPosition) {
        self.0.record(format!("cursor_position {position:?}"));
    }

    fn tiles(&self, frame: u32, tiles: Vec<RefineTile>) {
        self.0.record(format!("tiles {frame} {tiles:?}"));
    }

    fn failed(&self, failure: BackendFailure) {
        self.0.record(format!("failed {failure:?}"));
    }
}

impl DisplaySink for Heard {
    fn changed(&self, displays: Vec<DisplayInfo>) {
        self.0.record(format!("displays {displays:?}"));
    }
}

impl AudioSink for Heard {
    fn pcm(&self, capture_us: u64, samples: &[f32]) {
        self.0.record(format!("pcm {capture_us} {samples:?}"));
    }
}

impl ClipboardSink for Heard {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        self.0.record(format!("formats {formats:?}"));
    }
}

impl SystemSink for Heard {
    fn changed(&self, state: SystemState) {
        self.0.record(format!("state {state:?}"));
    }

    fn end_requested(&self) {
        self.0.record("end_requested");
    }
}

struct ViewerClipboard;

impl ClipboardProvider for ViewerClipboard {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        match format {
            ClipboardFormat::Html => Ok(ClipboardData::Html("<b>from the viewer</b>".to_owned())),
            _ => Err(CallError::Unsupported),
        }
    }
}

struct FakeStream {
    log: Recorder,
    sink: Option<Box<dyn StreamSink>>,
}

impl StreamBackend for FakeStream {
    fn caps(&self) -> CodecCaps {
        caps()
    }

    fn prepare(&mut self, display: u32) -> Result<(), CallError> {
        if display == 1 {
            Ok(())
        } else {
            Err(CallError::NotFound)
        }
    }

    fn start(
        &mut self,
        request: StreamRequest,
        sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        self.log.record(format!("start {request:?}"));
        sink.frame(encoded_frame());
        sink.dirty(1, &[Rect::new(0, 0, 64, 64)]);
        sink.cursor_shape(cursor_shape());
        sink.cursor_position(cursor_position());
        self.sink = Some(sink);
        Ok(stream_params())
    }

    fn stop(&mut self) {
        self.sink = None;
        self.log.record("stop");
    }

    fn set_bitrate(&mut self, bps: u32) {
        self.log.record(format!("set_bitrate {bps}"));
    }

    fn set_fps(&mut self, fps: u32) {
        self.log.record(format!("set_fps {fps}"));
    }

    fn hold_encoding(&mut self, on: bool) {
        self.log.record(format!("hold_encoding {on}"));
    }

    fn request_keyframe(&mut self) {
        self.log.record("request_keyframe");
    }

    fn reference_ltr(&mut self, frame: u32) {
        self.log.record(format!("reference_ltr {frame}"));
    }

    fn capture_tiles(&mut self, rects: &[Rect]) {
        self.log.record(format!("capture_tiles {rects:?}"));
        if let Some(sink) = &self.sink {
            sink.tiles(2, refine_tiles());
            sink.failed(BackendFailure::EncoderLost);
        }
    }
}

struct FakeInput(Recorder);

impl InputBackend for FakeInput {
    fn policy(&self) -> InputPolicy {
        input_policy()
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        self.0.record(format!("inject {input:?}"));
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        self.0.record(format!("type_text {text}"));
        Ok(())
    }

    fn release_all(&mut self) {
        self.0.record("release_all");
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

struct FakeDisplay(Recorder);

impl DisplayBackend for FakeDisplay {
    fn displays(&self) -> Vec<DisplayInfo> {
        vec![display_info()]
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        sink.changed(self.displays());
    }

    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        self.0.record(format!("set_mode {id} {mode:?}"));
        if id == 1 { Ok(()) } else { Err(CallError::NotFound) }
    }

    fn create_virtual(&mut self, mode: DisplayMode) -> Result<u32, CallError> {
        self.0.record(format!("create_virtual {mode:?}"));
        Ok(7)
    }

    fn resize_virtual(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        self.0.record(format!("resize_virtual {id} {mode:?}"));
        Ok(())
    }

    fn destroy_virtual(&mut self, id: u32) {
        self.0.record(format!("destroy_virtual {id}"));
    }

    fn snapshot(&self) -> Arrangement {
        Arrangement(Bytes::from_static(b"layout"))
    }

    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError> {
        if arrangement.0.is_empty() {
            Err(CallError::Failed("empty arrangement".to_owned()))
        } else {
            Ok(())
        }
    }
}

struct FakeAudio(Recorder);

impl AudioBackend for FakeAudio {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        sink.pcm(1_000, &[0.25, -0.5]);
        Ok(())
    }

    fn stop(&mut self) {
        self.0.record("stop");
    }
}

struct FakeClipboard {
    log: Recorder,
    promised: Option<(Vec<ClipboardFormat>, Box<dyn ClipboardProvider>)>,
}

impl ClipboardBackend for FakeClipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        sink.changed(vec![ClipboardFormat::Text, ClipboardFormat::Png]);
        Ok(())
    }

    fn unwatch(&mut self) {
        self.log.record("unwatch");
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        match &self.promised {
            Some((formats, provider)) if formats.contains(&format) => provider.provide(format),
            _ => Ok(ClipboardData::Text("from the agent".to_owned())),
        }
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        self.promised = Some((formats.to_vec(), provider));
        Ok(())
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        self.log.record(format!("write {items:?}"));
        Ok(())
    }
}

struct FakeSystem(Recorder);

impl SystemBackend for FakeSystem {
    fn state(&self) -> SystemState {
        system_state()
    }

    fn watch(&mut self, sink: Box<dyn SystemSink>) {
        sink.changed(system_state());
        sink.end_requested();
    }

    fn lock_screen(&mut self) -> Result<(), CallError> {
        self.0.record("lock_screen");
        Ok(())
    }

    fn hold_awake(&mut self, on: bool) {
        self.0.record(format!("hold_awake {on}"));
    }

    fn set_indicator(&mut self, indicator: Option<IndicatorInfo>) {
        self.0.record(format!("set_indicator {indicator:?}"));
    }
}

#[test]
fn stream_backend_carries_every_method_and_sink_event_across() {
    let pair = Pair::connected();
    let (log, agent_log) = recorder();
    let fake = FakeStream { log, sink: None };
    let mut stream =
        stream_backend_remote::Client::new(pair.remote(stream_backend_remote::servant(Box::new(fake))));
    let (heard, sink_log) = recorder();

    assert_eq!(stream.caps(), caps());
    assert_eq!(stream.prepare(1), Ok(()));
    assert_eq!(stream.prepare(9), Err(CallError::NotFound));
    assert_eq!(
        stream.start(stream_request(), Box::new(Heard(heard))),
        Ok(stream_params())
    );
    stream.set_bitrate(8_000_000);
    stream.set_fps(30);
    stream.hold_encoding(true);
    stream.request_keyframe();
    stream.reference_ltr(5);
    stream.capture_tiles(&[Rect::new(0, 0, 8, 8)]);
    stream.stop();

    assert_eq!(
        agent_log.take(8),
        [
            format!("start {:?}", stream_request()),
            "set_bitrate 8000000".to_owned(),
            "set_fps 30".to_owned(),
            "hold_encoding true".to_owned(),
            "request_keyframe".to_owned(),
            "reference_ltr 5".to_owned(),
            format!("capture_tiles {:?}", [Rect::new(0, 0, 8, 8)]),
            "stop".to_owned(),
        ]
    );
    assert_eq!(
        sink_log.take(6),
        [
            format!("frame {:?}", encoded_frame()),
            format!("dirty 1 {:?}", [Rect::new(0, 0, 64, 64)]),
            format!("cursor_shape {:?}", cursor_shape()),
            format!("cursor_position {:?}", cursor_position()),
            format!("tiles 2 {:?}", refine_tiles()),
            "failed EncoderLost".to_owned(),
        ]
    );
}

#[test]
fn input_backend_carries_every_method_across() {
    let pair = Pair::connected();
    let (log, agent_log) = recorder();
    let mut input = input_backend_remote::Client::new(
        pair.remote(input_backend_remote::servant(Box::new(FakeInput(log)))),
    );
    let click = HostInput::Button {
        button: MouseButton::Left,
        down: true,
        at: pointer(),
    };

    assert_eq!(input.policy(), input_policy());
    assert_eq!(input.inject(&click), Ok(()));
    assert_eq!(input.type_text("héllo"), Ok(()));
    input.release_all();
    assert_eq!(input.secure_attention(), Err(CallError::Unsupported));

    assert_eq!(
        agent_log.take(3),
        [
            format!("inject {click:?}"),
            "type_text héllo".to_owned(),
            "release_all".to_owned()
        ]
    );
}

#[test]
fn display_backend_carries_every_method_and_sink_event_across() {
    let pair = Pair::connected();
    let (log, agent_log) = recorder();
    let mut display = display_backend_remote::Client::new(
        pair.remote(display_backend_remote::servant(Box::new(FakeDisplay(log)))),
    );
    let (heard, sink_log) = recorder();

    assert_eq!(display.displays(), [display_info()]);
    display.watch(Box::new(Heard(heard)));
    assert_eq!(display.set_mode(1, display_mode()), Ok(()));
    assert_eq!(display.set_mode(2, display_mode()), Err(CallError::NotFound));
    assert_eq!(display.create_virtual(display_mode()), Ok(7));
    assert_eq!(display.resize_virtual(7, display_mode()), Ok(()));
    display.destroy_virtual(7);
    let snapshot = display.snapshot();
    assert_eq!(snapshot, Arrangement(Bytes::from_static(b"layout")));
    assert_eq!(display.restore(&snapshot), Ok(()));
    assert_eq!(
        display.restore(&Arrangement::default()),
        Err(CallError::Failed("empty arrangement".to_owned()))
    );

    assert_eq!(sink_log.take(1), [format!("displays {:?}", [display_info()])]);
    assert_eq!(
        agent_log.take(5),
        [
            format!("set_mode 1 {:?}", display_mode()),
            format!("set_mode 2 {:?}", display_mode()),
            format!("create_virtual {:?}", display_mode()),
            format!("resize_virtual 7 {:?}", display_mode()),
            "destroy_virtual 7".to_owned(),
        ]
    );
}

#[test]
fn audio_backend_carries_every_method_and_sink_event_across() {
    let pair = Pair::connected();
    let (log, agent_log) = recorder();
    let mut audio = audio_backend_remote::Client::new(
        pair.remote(audio_backend_remote::servant(Box::new(FakeAudio(log)))),
    );
    let (heard, sink_log) = recorder();

    assert_eq!(audio.start(Box::new(Heard(heard))), Ok(()));
    audio.stop();

    assert_eq!(sink_log.take(1), ["pcm 1000 [0.25, -0.5]"]);
    assert_eq!(agent_log.take(1), ["stop"]);
}

#[test]
fn clipboard_backend_carries_every_method_and_fulfils_a_promise_by_calling_back() {
    let pair = Pair::connected();
    let (log, agent_log) = recorder();
    let fake = FakeClipboard { log, promised: None };
    let mut clipboard =
        clipboard_backend_remote::Client::new(pair.remote(clipboard_backend_remote::servant(Box::new(fake))));
    let (heard, sink_log) = recorder();
    let files = [ClipboardData::Files(vec![PathBuf::from(
        "/Users/alice/notes.txt",
    )])];

    assert_eq!(clipboard.watch(Box::new(Heard(heard))), Ok(()));
    assert_eq!(
        clipboard.read(ClipboardFormat::Html),
        Ok(ClipboardData::Text("from the agent".to_owned()))
    );
    assert_eq!(
        clipboard.promise(
            &[ClipboardFormat::Html, ClipboardFormat::Png],
            Box::new(ViewerClipboard)
        ),
        Ok(())
    );
    assert_eq!(
        clipboard.read(ClipboardFormat::Html),
        Ok(ClipboardData::Html("<b>from the viewer</b>".to_owned()))
    );
    assert_eq!(clipboard.read(ClipboardFormat::Png), Err(CallError::Unsupported));
    assert_eq!(clipboard.write(&files), Ok(()));
    clipboard.unwatch();

    assert_eq!(sink_log.take(1), ["formats [Text, Png]"]);
    assert_eq!(
        agent_log.take(2),
        [format!("write {files:?}"), "unwatch".to_owned()]
    );
}

#[test]
fn system_backend_carries_every_method_and_sink_event_across() {
    let pair = Pair::connected();
    let (log, agent_log) = recorder();
    let mut system = system_backend_remote::Client::new(
        pair.remote(system_backend_remote::servant(Box::new(FakeSystem(log)))),
    );
    let (heard, sink_log) = recorder();
    let indicator = IndicatorInfo {
        device_name: "Mac mini".to_owned(),
        user_name: "alice@example.com".to_owned(),
        role: Role::Control,
    };

    assert_eq!(system.state(), system_state());
    system.watch(Box::new(Heard(heard)));
    assert_eq!(system.lock_screen(), Ok(()));
    system.hold_awake(true);
    system.set_indicator(Some(indicator.clone()));
    system.set_indicator(None);

    assert_eq!(
        sink_log.take(2),
        [format!("state {:?}", system_state()), "end_requested".to_owned()]
    );
    assert_eq!(
        agent_log.take(4),
        [
            "lock_screen".to_owned(),
            "hold_awake true".to_owned(),
            format!("set_indicator {:?}", Some(indicator)),
            "set_indicator None".to_owned(),
        ]
    );
}

#[test]
fn every_backend_reports_disconnected_once_the_agent_is_gone() {
    let pair = Pair::connected();
    let (log, _agent_log) = recorder();
    let mut stream = stream_backend_remote::Client::new(pair.remote(stream_backend_remote::servant(
        Box::new(FakeStream {
            log: log.clone(),
            sink: None,
        }),
    )));
    let mut input = input_backend_remote::Client::new(
        pair.remote(input_backend_remote::servant(Box::new(FakeInput(log.clone())))),
    );
    let mut display = display_backend_remote::Client::new(pair.remote(display_backend_remote::servant(
        Box::new(FakeDisplay(log.clone())),
    )));
    let mut audio = audio_backend_remote::Client::new(
        pair.remote(audio_backend_remote::servant(Box::new(FakeAudio(log.clone())))),
    );
    let mut clipboard = clipboard_backend_remote::Client::new(pair.remote(
        clipboard_backend_remote::servant(Box::new(FakeClipboard {
            log: log.clone(),
            promised: None,
        })),
    ));
    let mut system = system_backend_remote::Client::new(
        pair.remote(system_backend_remote::servant(Box::new(FakeSystem(log)))),
    );
    let (heard, _sink_log) = recorder();

    pair.agent_hangs_up();

    assert_eq!(stream.caps(), CodecCaps::default());
    assert_eq!(
        stream.start(stream_request(), Box::new(Heard(heard.clone()))),
        Err(CallError::Disconnected)
    );
    assert_eq!(input.policy(), InputPolicy::default());
    assert_eq!(
        input.inject(&HostInput::PointerMove(pointer())),
        Err(CallError::Disconnected)
    );
    assert_eq!(display.displays(), []);
    assert_eq!(display.snapshot(), Arrangement::default());
    assert_eq!(
        display.create_virtual(display_mode()),
        Err(CallError::Disconnected)
    );
    assert_eq!(audio.start(Box::new(Heard(heard))), Err(CallError::Disconnected));
    assert_eq!(
        clipboard.read(ClipboardFormat::Text),
        Err(CallError::Disconnected)
    );
    assert_eq!(
        clipboard.promise(&[ClipboardFormat::Text], Box::new(ViewerClipboard)),
        Err(CallError::Disconnected)
    );
    assert_eq!(system.state(), SystemState::default());
    assert_eq!(system.lock_screen(), Err(CallError::Disconnected));
    stream.stop();
    input.release_all();
    display.destroy_virtual(7);
    audio.stop();
    clipboard.unwatch();
    system.hold_awake(false);
}
