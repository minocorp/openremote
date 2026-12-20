use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

use openremote_media::{
    Arrangement, AudioSink, BackendFailure, Chroma, ClipboardData, ClipboardFormat, ClipboardProvider,
    ClipboardSink, Codec, CodecCaps, ColorSpace, CursorPosition, CursorShape, DisplayInfo, DisplayMode,
    DisplaySink, EncodedFrame, HostInput, IndicatorInfo, InputPolicy, Point, Rect, RefineTile, RepeatPolicy,
    Size, StreamParams, StreamRequest, StreamSink, SystemSink, SystemState,
};
use tokio::io::duplex;

use super::*;

const KEYFRAME_BYTES: usize = 3 << 20;

type Log = Arc<Mutex<Vec<String>>>;

struct Fake {
    log: Log,
    stream_sink: Option<Box<dyn StreamSink>>,
}

impl Fake {
    fn boxed(log: &Log) -> Box<Self> {
        Box::new(Self {
            log: Arc::clone(log),
            stream_sink: None,
        })
    }

    fn record(&self, entry: impl Into<String>) {
        self.log.lock().unwrap().push(entry.into());
    }
}

fn backends(log: &Log) -> AgentBackends {
    AgentBackends {
        stream: Fake::boxed(log),
        input: Fake::boxed(log),
        display: Fake::boxed(log),
        audio: Fake::boxed(log),
        clipboard: Fake::boxed(log),
        system: Fake::boxed(log),
    }
}

fn display() -> DisplayInfo {
    DisplayInfo {
        id: 1,
        name: "Fake Monitor".into(),
        pixel_size: Size::new(3840, 2160),
        logical_size: Size::new(2560, 1440),
        scale_milli: 1500,
        refresh_millihz: 60_000,
        origin: Point::default(),
        is_primary: true,
        is_virtual: false,
    }
}

fn request() -> StreamRequest {
    StreamRequest {
        epoch: 4,
        display: 1,
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        pixel_size: Size::new(3840, 2160),
        fps: 60,
        bitrate: 20_000_000,
        ltr: true,
    }
}

impl StreamBackend for Fake {
    fn caps(&self) -> CodecCaps {
        CodecCaps {
            probed_with: "Fake GPU 1.0".into(),
            ..CodecCaps::default()
        }
    }

    fn prepare(&mut self, display: u32) -> Result<(), CallError> {
        self.record(format!("prepare {display}"));
        Ok(())
    }

    fn start(
        &mut self,
        request: StreamRequest,
        sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        sink.frame(EncodedFrame {
            epoch: request.epoch,
            frame: 0,
            keyframe: true,
            ltr: request.ltr,
            capture_us: 10,
            ready_us: 20,
            data: Bytes::from(vec![7; KEYFRAME_BYTES]),
        });
        self.stream_sink = Some(sink);
        Ok(StreamParams {
            codec: request.codec,
            chroma: request.chroma,
            bit_depth: request.bit_depth,
            pixel_size: request.pixel_size,
            fps: request.fps,
            color: ColorSpace::Srgb,
            ltr: request.ltr,
        })
    }

    fn stop(&mut self) {
        self.stream_sink = None;
        self.record("stop");
    }

    fn set_bitrate(&mut self, bps: u32) {
        self.record(format!("bitrate {bps}"));
    }

    fn set_fps(&mut self, fps: u32) {
        self.record(format!("fps {fps}"));
    }

    fn hold_encoding(&mut self, on: bool) {
        self.record(format!("hold {on}"));
    }

    fn request_keyframe(&mut self) {
        self.record("keyframe");
    }

    fn reference_ltr(&mut self, frame: u32) {
        self.record(format!("ltr {frame}"));
    }

    fn capture_tiles(&mut self, rects: &[Rect]) {
        self.record(format!("tiles {}", rects.len()));
    }
}

impl InputBackend for Fake {
    fn policy(&self) -> InputPolicy {
        InputPolicy {
            repeat: RepeatPolicy::HostGenerates {
                delay_ms: 500,
                interval_ms: 33,
            },
            paste_shortcut: vec![openremote_media::keymap::usage::LEFT_CONTROL],
        }
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        self.record(format!("inject {input:?}"));
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        self.record(format!("type {text}"));
        Ok(())
    }

    fn release_all(&mut self) {
        self.record("release all");
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        self.record("secure attention in the agent");
        Err(CallError::Unsupported)
    }
}

impl DisplayBackend for Fake {
    fn displays(&self) -> Vec<DisplayInfo> {
        vec![display()]
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        sink.changed(vec![display()]);
    }

    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        self.record(format!("mode {id} {}x{}", mode.pixel_size.w, mode.pixel_size.h));
        Ok(())
    }

    fn create_virtual(&mut self, _mode: DisplayMode) -> Result<u32, CallError> {
        Ok(9)
    }

    fn resize_virtual(&mut self, _id: u32, _mode: DisplayMode) -> Result<(), CallError> {
        Ok(())
    }

    fn destroy_virtual(&mut self, id: u32) {
        self.record(format!("destroy {id}"));
    }

    fn snapshot(&self) -> Arrangement {
        Arrangement(Bytes::from_static(b"arrangement"))
    }

    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError> {
        self.record(format!("restore {}", arrangement.0.len()));
        Ok(())
    }
}

impl AudioBackend for Fake {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        sink.pcm(1_000, &[0.25; 960]);
        Ok(())
    }

    fn stop(&mut self) {
        self.record("audio stop");
    }
}

impl ClipboardBackend for Fake {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        sink.changed(vec![ClipboardFormat::Text]);
        Ok(())
    }

    fn unwatch(&mut self) {
        self.record("unwatch");
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        match format {
            ClipboardFormat::Text => Ok(ClipboardData::Text("from the host".into())),
            _ => Err(CallError::NotFound),
        }
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        for format in formats {
            let answer = provider.provide(*format);
            self.record(format!("provided {answer:?}"));
        }
        Ok(())
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        self.record(format!("write {}", items.len()));
        Ok(())
    }
}

impl SystemBackend for Fake {
    fn state(&self) -> SystemState {
        SystemState {
            secure_desktop: true,
            ..SystemState::default()
        }
    }

    fn watch(&mut self, sink: Box<dyn SystemSink>) {
        sink.end_requested();
    }

    fn lock_screen(&mut self) -> Result<(), CallError> {
        self.record("lock");
        Ok(())
    }

    fn hold_awake(&mut self, on: bool) {
        self.record(format!("awake {on}"));
    }

    fn set_indicator(&mut self, indicator: Option<IndicatorInfo>) {
        self.record(format!("indicator {}", indicator.is_some()));
    }
}

struct Forward<T>(Mutex<mpsc::Sender<T>>);

impl<T> Forward<T> {
    fn new() -> (Box<Self>, mpsc::Receiver<T>) {
        let (sender, receiver) = mpsc::channel();
        (Box::new(Self(Mutex::new(sender))), receiver)
    }

    fn send(&self, value: T) {
        self.0.lock().unwrap().send(value).ok();
    }
}

impl StreamSink for Forward<EncodedFrame> {
    fn frame(&self, frame: EncodedFrame) {
        self.send(frame);
    }

    fn dirty(&self, _frame: u32, _rects: &[Rect]) {}

    fn cursor_shape(&self, _shape: CursorShape) {}

    fn cursor_position(&self, _position: CursorPosition) {}

    fn tiles(&self, _frame: u32, _tiles: Vec<RefineTile>) {}

    fn failed(&self, _failure: BackendFailure) {}
}

impl AudioSink for Forward<Vec<f32>> {
    fn pcm(&self, _capture_us: u64, samples: &[f32]) {
        self.send(samples.to_vec());
    }
}

impl SystemSink for Forward<&'static str> {
    fn changed(&self, _state: SystemState) {}

    fn end_requested(&self) {
        self.send("end requested");
    }
}

struct Pasted;

impl ClipboardProvider for Pasted {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        match format {
            ClipboardFormat::Text => Ok(ClipboardData::Text("from the viewer".into())),
            _ => Err(CallError::NotFound),
        }
    }
}

static SERVICE_SAS_ATTEMPTS: AtomicUsize = AtomicUsize::new(0);

fn sas_refused_by_policy() -> Result<(), CallError> {
    SERVICE_SAS_ATTEMPTS.fetch_add(1, Ordering::SeqCst);
    Err(CallError::PermissionDenied)
}

struct Rig {
    clients: AgentClients,
    serving: JoinHandle<Result<(), IpcError>>,
    agent: JoinHandle<Result<(), IpcError>>,
    log: Log,
}

async fn connected() -> Rig {
    let log = Log::default();
    let (service_end, agent_end) = duplex(1 << 16);
    let agent = tokio::spawn(serve_agent(agent_end, backends(&log)));
    let (clients, serving) = connect_agent(service_end, sas_refused_by_policy).await.unwrap();
    Rig {
        clients,
        serving,
        agent,
        log,
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap()
}

fn entries(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_agent_backend_answers_the_service_through_the_pipe() {
    let Rig { clients, log, .. } = connected().await;
    let answers = blocking(move || {
        let mut clients = clients;
        (
            clients.stream.caps().probed_with,
            clients.display.displays(),
            clients.display.snapshot(),
            clients.input.policy(),
            clients.clipboard.read(ClipboardFormat::Text),
            clients.clipboard.read(ClipboardFormat::Png),
            clients.system.state().secure_desktop,
            clients.display.create_virtual(DisplayMode {
                pixel_size: Size::new(1920, 1080),
                scale_milli: 1000,
                refresh_millihz: 60_000,
            }),
            clients.system.lock_screen(),
        )
    })
    .await;
    assert_eq!(answers.0, "Fake GPU 1.0");
    assert_eq!(answers.1, [display()]);
    assert_eq!(answers.2, Arrangement(Bytes::from_static(b"arrangement")));
    assert_eq!(
        answers.3.paste_shortcut,
        [openremote_media::keymap::usage::LEFT_CONTROL]
    );
    assert_eq!(answers.4, Ok(ClipboardData::Text("from the host".into())));
    assert_eq!(answers.5, Err(CallError::NotFound));
    assert!(answers.6);
    assert_eq!(answers.7, Ok(9));
    assert_eq!(answers.8, Ok(()));
    assert_eq!(entries(&log), ["lock"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn posted_calls_reach_the_agent_in_order() {
    let Rig { clients, log, .. } = connected().await;
    blocking(move || {
        let mut clients = clients;
        clients.stream.prepare(2).unwrap();
        clients.stream.set_bitrate(8_000_000);
        clients.stream.set_fps(30);
        clients.stream.hold_encoding(true);
        clients.stream.request_keyframe();
        clients.stream.reference_ltr(42);
        clients.input.release_all();
        clients.system.hold_awake(true);
        clients.display.destroy_virtual(9);
        clients.display.snapshot();
    })
    .await;
    assert_eq!(
        entries(&log),
        [
            "prepare 2",
            "bitrate 8000000",
            "fps 30",
            "hold true",
            "keyframe",
            "ltr 42",
            "release all",
            "awake true",
            "destroy 9"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_keyframe_larger_than_a_protocol_message_reaches_the_service_sink() {
    let Rig { clients, .. } = connected().await;
    let (sink, frames) = Forward::<EncodedFrame>::new();
    let (params, frame) = blocking(move || {
        let mut clients = clients;
        let params = clients.stream.start(request(), sink);
        (params, frames.recv().unwrap())
    })
    .await;
    assert_eq!(params.map(|params| params.chroma), Ok(Chroma::Yuv444));
    assert_eq!(frame.epoch, 4);
    assert!(frame.keyframe);
    assert_eq!(frame.data.len(), KEYFRAME_BYTES);
}

#[tokio::test(flavor = "multi_thread")]
async fn sinks_handed_to_the_agent_call_back_into_the_service() {
    let Rig { clients, .. } = connected().await;
    let (audio, pcm) = Forward::<Vec<f32>>::new();
    let (system, ends) = Forward::<&'static str>::new();
    let (samples, end) = blocking(move || {
        let mut clients = clients;
        clients.audio.start(audio).unwrap();
        clients.system.watch(system);
        (pcm.recv().unwrap(), ends.recv().unwrap())
    })
    .await;
    assert_eq!(samples, vec![0.25; 960]);
    assert_eq!(end, "end requested");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clipboard_promise_is_fulfilled_by_the_service_while_the_agent_waits() {
    let Rig { clients, log, .. } = connected().await;
    let promised = blocking(move || {
        let mut clients = clients;
        clients
            .clipboard
            .promise(&[ClipboardFormat::Text, ClipboardFormat::Files], Box::new(Pasted))
    })
    .await;
    assert_eq!(promised, Ok(()));
    assert_eq!(
        entries(&log),
        ["provided Ok(Text(\"from the viewer\"))", "provided Err(NotFound)"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn secure_attention_is_answered_by_the_service_and_never_reaches_the_agent() {
    let Rig { clients, log, .. } = connected().await;
    let before = SERVICE_SAS_ATTEMPTS.load(Ordering::SeqCst);
    let sent = blocking(move || {
        let mut clients = clients;
        let sent = clients.input.secure_attention();
        clients.input.release_all();
        clients.stream.caps();
        sent
    })
    .await;
    assert_eq!(sent, Err(CallError::PermissionDenied));
    assert_eq!(SERVICE_SAS_ATTEMPTS.load(Ordering::SeqCst), before + 1);
    assert_eq!(entries(&log), ["release all"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_clients_are_disconnected_once_the_agent_is_gone() {
    let Rig {
        clients,
        serving,
        agent,
        ..
    } = connected().await;
    agent.abort();
    assert!(agent.await.unwrap_err().is_cancelled());
    assert_eq!(serving.await.unwrap(), Ok(()));
    let failed = blocking(move || {
        let mut clients = clients;
        (clients.system.lock_screen(), clients.stream.caps())
    })
    .await;
    assert_eq!(failed.0, Err(CallError::Disconnected));
    assert_eq!(failed.1, CodecCaps::default());
}
