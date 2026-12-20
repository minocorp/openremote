use std::process::Stdio;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use openremote_integration::{AgentRoots, PeerLink, answer, roots};
use openremote_ipc::Peer;
use openremote_media::remote::Endpoint;
use openremote_media::{
    AudioBackend, AudioSink, BackendFailure, CallError, Chroma, ClipboardBackend, ClipboardData,
    ClipboardFormat, ClipboardProvider, ClipboardSink, Codec, CursorPosition, CursorShape, DisplayBackend,
    DisplayInfo, DisplayMode, DisplaySink, EncodedFrame, HostInput, IndicatorInfo, InputBackend, Rect,
    RefineTile, Role, Size, StreamBackend, StreamRequest, StreamSink, SystemBackend, SystemSink, SystemState,
    audio_backend_remote, clipboard_backend_remote, display_backend_remote, input_backend_remote,
    stream_backend_remote, system_backend_remote,
};
use openremote_testkit::{FakeDisplays, FakeInput, FakeStream, FakeSystem, FrameStamp};
use tokio::process::{Child, Command};
use tokio::runtime::Runtime;

const WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
enum Heard {
    Frame { frame: u32, keyframe: bool },
    Dirty(u32),
    Tiles { frame: u32, count: usize },
    Displays(Vec<DisplayInfo>),
    Pcm(usize),
    Clipboard(Vec<ClipboardFormat>),
    EndRequested,
    Other,
}

#[derive(Clone)]
struct Ear(Sender<Heard>);

impl Ear {
    fn hear(&self, heard: Heard) {
        self.0.send(heard).unwrap();
    }
}

impl StreamSink for Ear {
    fn frame(&self, frame: EncodedFrame) {
        assert_eq!(
            FrameStamp::read(&frame.data).map(|stamp| (stamp.frame, stamp.keyframe)),
            Some((frame.frame, frame.keyframe))
        );
        self.hear(Heard::Frame {
            frame: frame.frame,
            keyframe: frame.keyframe,
        });
    }

    fn dirty(&self, frame: u32, _: &[Rect]) {
        self.hear(Heard::Dirty(frame));
    }

    fn cursor_shape(&self, _: CursorShape) {
        self.hear(Heard::Other);
    }

    fn cursor_position(&self, _: CursorPosition) {
        self.hear(Heard::Other);
    }

    fn tiles(&self, frame: u32, tiles: Vec<RefineTile>) {
        self.hear(Heard::Tiles {
            frame,
            count: tiles.len(),
        });
    }

    fn failed(&self, _: BackendFailure) {
        self.hear(Heard::Other);
    }
}

impl DisplaySink for Ear {
    fn changed(&self, displays: Vec<DisplayInfo>) {
        self.hear(Heard::Displays(displays));
    }
}

impl AudioSink for Ear {
    fn pcm(&self, _: u64, samples: &[f32]) {
        self.hear(Heard::Pcm(samples.len()));
    }
}

impl ClipboardSink for Ear {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        self.hear(Heard::Clipboard(formats));
    }
}

impl SystemSink for Ear {
    fn changed(&self, _: SystemState) {
        self.hear(Heard::Other);
    }

    fn end_requested(&self) {
        self.hear(Heard::EndRequested);
    }
}

struct ParentClipboard;

impl ClipboardProvider for ParentClipboard {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        match format {
            ClipboardFormat::Text => Ok(ClipboardData::Text("promised by the parent".to_owned())),
            _ => Err(CallError::NotFound),
        }
    }
}

struct Agent {
    runtime: Runtime,
    endpoint: Endpoint,
    roots: AgentRoots,
    child: Option<Child>,
}

impl Agent {
    fn spawn() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let (endpoint, roots, child) = runtime.block_on(async {
            let mut child = Command::new(env!("CARGO_BIN_EXE_fake-agent"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let pipes = tokio::io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
            let (peer, inbox) = Peer::open(pipes);
            let endpoint = Endpoint::new(PeerLink::new(peer.clone(), tokio::runtime::Handle::current()));
            tokio::spawn(answer(inbox, endpoint.clone(), Vec::new()));
            let handles = tokio::time::timeout(WAIT, roots(&peer)).await.unwrap().unwrap();
            (endpoint, AgentRoots::from_handles(&handles).unwrap(), child)
        });
        Self {
            runtime,
            endpoint,
            roots,
            child: Some(child),
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let child = self.child.take();
        self.runtime.block_on(async move { drop(child) });
    }
}

fn ear() -> (Ear, Receiver<Heard>) {
    let (sender, receiver) = mpsc::channel();
    (Ear(sender), receiver)
}

fn next(heard: &Receiver<Heard>) -> Heard {
    heard.recv_timeout(WAIT).expect("the agent called back")
}

fn request() -> StreamRequest {
    StreamRequest {
        epoch: 4,
        display: 1,
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        pixel_size: Size::new(1_280, 800),
        fps: 60,
        bitrate: 2_000_000,
        ltr: false,
    }
}

#[test]
fn a_stream_backend_in_another_process_starts_and_calls_its_sink_back() {
    let agent = Agent::spawn();
    let mut stream = stream_backend_remote::Client::new(agent.endpoint.import(agent.roots.stream));
    assert_eq!(stream.caps(), FakeStream::default().caps());
    assert_eq!(stream.prepare(1), Ok(()));
    let (sink, heard) = ear();
    let params = stream.start(request(), Box::new(sink)).unwrap();
    assert_eq!(
        (params.codec, params.pixel_size),
        (Codec::Hevc, Size::new(1_280, 800))
    );
    assert_eq!(next(&heard), Heard::Dirty(0));
    assert_eq!(
        next(&heard),
        Heard::Frame {
            frame: 0,
            keyframe: true
        }
    );
    stream.set_bitrate(1_000_000);
    stream.request_keyframe();
    assert_eq!(next(&heard), Heard::Dirty(1));
    assert_eq!(
        next(&heard),
        Heard::Frame {
            frame: 1,
            keyframe: true
        }
    );
    stream.capture_tiles(&[Rect::new(0, 0, 256, 256)]);
    assert_eq!(next(&heard), Heard::Tiles { frame: 1, count: 1 });
    assert_eq!(next(&heard), Heard::Dirty(2));
    assert_eq!(
        next(&heard),
        Heard::Frame {
            frame: 2,
            keyframe: false
        }
    );
    stream.stop();
    stream.request_keyframe();
    assert_eq!(stream.caps(), FakeStream::default().caps());
    assert!(heard.try_recv().is_err());
}

#[test]
fn input_and_display_backends_in_another_process_answer_like_the_fakes() {
    let agent = Agent::spawn();
    let mut input = input_backend_remote::Client::new(agent.endpoint.import(agent.roots.input));
    let mut local = FakeInput::default();
    assert_eq!(input.policy(), local.policy());
    assert_eq!(
        input.inject(&HostInput::Key {
            usage: 0x0007_0004,
            down: true
        }),
        Ok(())
    );
    assert_eq!(input.type_text("héllo"), Ok(()));
    input.release_all();
    assert_eq!(input.secure_attention(), local.secure_attention());

    let mut displays = display_backend_remote::Client::new(agent.endpoint.import(agent.roots.displays));
    let expected = FakeDisplays::default().displays();
    assert_eq!(displays.displays(), expected);
    let (sink, heard) = ear();
    displays.watch(Box::new(sink));
    assert_eq!(next(&heard), Heard::Displays(expected));
    let mode = DisplayMode {
        pixel_size: Size::new(1_920, 1_080),
        scale_milli: 1_000,
        refresh_millihz: 60_000,
    };
    let created = displays.create_virtual(mode).unwrap();
    assert_eq!(Some(created), FakeDisplays::default().create_virtual(mode).ok());
    assert_eq!(displays.resize_virtual(created, mode), Ok(()));
    displays.destroy_virtual(created);
}

#[test]
fn audio_and_system_backends_in_another_process_call_their_sinks_back() {
    let agent = Agent::spawn();
    let mut audio = audio_backend_remote::Client::new(agent.endpoint.import(agent.roots.audio));
    let (sink, heard) = ear();
    assert_eq!(audio.start(Box::new(sink)), Ok(()));
    assert!(matches!(next(&heard), Heard::Pcm(samples) if samples > 0));
    audio.stop();

    let mut system = system_backend_remote::Client::new(agent.endpoint.import(agent.roots.system));
    assert_eq!(system.state(), FakeSystem::default().state());
    let (sink, heard) = ear();
    system.watch(Box::new(sink));
    assert_eq!(next(&heard), Heard::EndRequested);
    system.hold_awake(true);
    system.set_indicator(Some(IndicatorInfo {
        device_name: "iPad".to_owned(),
        user_name: "alice@example.com".to_owned(),
        role: Role::Control,
    }));
    assert_eq!(system.lock_screen(), Ok(()));
}

#[test]
fn a_clipboard_in_another_process_pulls_a_promise_back_through_the_reverse_provider() {
    let agent = Agent::spawn();
    let mut clipboard = clipboard_backend_remote::Client::new(agent.endpoint.import(agent.roots.clipboard));
    let (sink, heard) = ear();
    assert_eq!(clipboard.watch(Box::new(sink)), Ok(()));
    let copied = ClipboardData::Text("copied in the agent".to_owned());
    assert_eq!(clipboard.write(std::slice::from_ref(&copied)), Ok(()));
    assert_eq!(next(&heard), Heard::Clipboard(vec![ClipboardFormat::Text]));
    assert_eq!(clipboard.read(ClipboardFormat::Text), Ok(copied));

    assert_eq!(
        clipboard.promise(&[ClipboardFormat::Text], Box::new(ParentClipboard)),
        Ok(())
    );
    assert_eq!(
        clipboard.read(ClipboardFormat::Text),
        Ok(ClipboardData::Text("promised by the parent".to_owned()))
    );
    assert_eq!(clipboard.read(ClipboardFormat::Png), Err(CallError::NotFound));
    clipboard.unwatch();
}
