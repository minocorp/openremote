use std::sync::Arc;

use openremote_media::{
    AudioSink, BackendFailure, CallError, Chroma, ClipboardData, ClipboardFormat, ClipboardProvider,
    ClipboardSink, Codec, CodecCaps, CursorPosition, CursorShape, DisplayInfo, DisplayMode, DisplaySink,
    EncodedFrame, HostCondition, HostInput, IndicatorInfo, InputPolicy, Rect, RefineTile, Role, Size,
    StreamRequest, StreamSink, SystemSink, SystemState,
};
use openremote_testkit::{
    AudioCall, ClipboardCall, DisplayCall, FakeAudio, FakeClipboard, FakeDisplays, FakeInput, FakeStream,
    FakeSystem, InputCall, StreamCall, SystemCall,
};
use parking_lot::Mutex;

use super::*;

#[derive(Default)]
struct Fakes {
    stream: FakeStream,
    input: FakeInput,
    displays: FakeDisplays,
    audio: FakeAudio,
    clipboard: FakeClipboard,
    system: FakeSystem,
}

impl Fakes {
    fn backends(&self) -> Backends {
        Backends {
            stream: Box::new(self.stream.clone()),
            input: Box::new(self.input.clone()),
            displays: Box::new(self.displays.clone()),
            audio: Box::new(self.audio.clone()),
            clipboard: Box::new(self.clipboard.clone()),
            system: Box::new(self.system.clone()),
        }
    }
}

#[derive(Default)]
struct Heard {
    failures: Mutex<Vec<BackendFailure>>,
    displays: Mutex<Vec<Vec<DisplayInfo>>>,
    states: Mutex<Vec<SystemState>>,
    copies: Mutex<Vec<Vec<ClipboardFormat>>>,
}

#[derive(Clone, Default)]
struct Ear(Arc<Heard>);

impl Ear {
    fn failures(&self) -> Vec<BackendFailure> {
        self.0.failures.lock().clone()
    }

    fn displays(&self) -> Vec<Vec<DisplayInfo>> {
        self.0.displays.lock().clone()
    }

    fn states(&self) -> Vec<SystemState> {
        self.0.states.lock().clone()
    }

    fn copies(&self) -> Vec<Vec<ClipboardFormat>> {
        self.0.copies.lock().clone()
    }
}

impl StreamSink for Ear {
    fn frame(&self, _frame: EncodedFrame) {}

    fn dirty(&self, _frame: u32, _rects: &[Rect]) {}

    fn cursor_shape(&self, _shape: CursorShape) {}

    fn cursor_position(&self, _position: CursorPosition) {}

    fn tiles(&self, _frame: u32, _tiles: Vec<RefineTile>) {}

    fn failed(&self, failure: BackendFailure) {
        self.0.failures.lock().push(failure);
    }
}

impl DisplaySink for Ear {
    fn changed(&self, displays: Vec<DisplayInfo>) {
        self.0.displays.lock().push(displays);
    }
}

impl SystemSink for Ear {
    fn changed(&self, state: SystemState) {
        self.0.states.lock().push(state);
    }

    fn end_requested(&self) {}
}

impl ClipboardSink for Ear {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        self.0.copies.lock().push(formats);
    }
}

impl AudioSink for Ear {
    fn pcm(&self, _capture_us: u64, _samples: &[f32]) {}
}

struct ViewerText;

impl ClipboardProvider for ViewerText {
    fn provide(&self, _format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        Ok(ClipboardData::Text("from the viewer".to_owned()))
    }
}

fn attached(relay: &Relay) -> Fakes {
    let fakes = Fakes::default();
    relay.attach(fakes.backends());
    fakes
}

fn request() -> StreamRequest {
    StreamRequest {
        epoch: 1,
        display: 1,
        codec: Codec::H264,
        chroma: Chroma::Yuv420,
        bit_depth: 8,
        pixel_size: Size { w: 1920, h: 1080 },
        fps: 60,
        bitrate: 8_000_000,
        ltr: false,
    }
}

fn mode() -> DisplayMode {
    DisplayMode {
        pixel_size: Size { w: 1280, h: 800 },
        scale_milli: 1000,
        refresh_millihz: 60_000,
    }
}

fn indicator() -> IndicatorInfo {
    IndicatorInfo {
        device_name: "Mac mini".to_owned(),
        user_name: "alice@example.com".to_owned(),
        role: Role::Control,
    }
}

fn locked() -> SystemState {
    SystemState {
        conditions: vec![HostCondition::LockedUnviewable],
        ..SystemState::default()
    }
}

fn key() -> HostInput {
    HostInput::Key { usage: 4, down: true }
}

#[test]
fn without_an_agent_calls_report_a_disconnect_and_queries_answer_empty() {
    let mut backends = Relay::new().backends();
    assert_eq!(backends.stream.prepare(1).err(), Some(CallError::Disconnected));
    assert_eq!(
        backends.stream.start(request(), Box::new(Ear::default())).err(),
        Some(CallError::Disconnected)
    );
    assert_eq!(backends.input.inject(&key()), Err(CallError::Disconnected));
    assert_eq!(backends.input.secure_attention(), Err(CallError::Disconnected));
    assert_eq!(
        backends.displays.set_mode(1, mode()),
        Err(CallError::Disconnected)
    );
    assert_eq!(
        backends.audio.start(Box::new(Ear::default())),
        Err(CallError::Disconnected)
    );
    assert_eq!(
        backends.clipboard.read(ClipboardFormat::Text),
        Err(CallError::Disconnected)
    );
    assert_eq!(backends.system.lock_screen(), Err(CallError::Disconnected));
    assert_eq!(backends.stream.caps(), CodecCaps::default());
    assert_eq!(backends.displays.displays(), []);
    assert_eq!(backends.system.state(), SystemState::default());
    assert_eq!(backends.input.policy(), InputPolicy::default());
    backends.stream.request_keyframe();
    backends.input.release_all();
    backends.displays.destroy_virtual(7);
}

#[test]
fn calls_reach_the_attached_agent() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    let fakes = attached(&relay);
    backends.stream.prepare(1).unwrap();
    backends.input.inject(&key()).unwrap();
    backends.input.type_text("hello").unwrap();
    backends.displays.set_mode(1, mode()).unwrap();
    backends.system.lock_screen().unwrap();
    backends
        .clipboard
        .write(&[ClipboardData::Text("note".to_owned())])
        .unwrap();
    assert_eq!(fakes.stream.calls(), [StreamCall::Prepare(1)]);
    assert_eq!(
        fakes.input.calls(),
        [InputCall::Inject(key()), InputCall::TypeText("hello".to_owned())]
    );
    assert_eq!(
        fakes.displays.calls(),
        [DisplayCall::SetMode { id: 1, mode: mode() }]
    );
    assert_eq!(fakes.system.calls(), [SystemCall::LockScreen]);
    assert_eq!(
        fakes.clipboard.contents(),
        [ClipboardData::Text("note".to_owned())]
    );
    assert_eq!(backends.displays.displays(), fakes.displays.displays());
}

#[test]
fn after_the_agent_leaves_calls_report_a_disconnect_again() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    let fakes = attached(&relay);
    relay.detach();
    assert_eq!(backends.input.inject(&key()), Err(CallError::Disconnected));
    assert_eq!(fakes.input.calls(), []);
}

#[test]
fn a_running_stream_is_reported_lost_to_the_host_when_a_new_agent_arrives() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    let ear = Ear::default();
    backends.stream.start(request(), Box::new(ear.clone())).unwrap();
    relay.detach();
    assert_eq!(ear.failures(), []);
    attached(&relay);
    assert_eq!(ear.failures(), [BackendFailure::CaptureLost]);
}

#[test]
fn a_stopped_stream_is_left_alone_when_a_new_agent_arrives() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    let ear = Ear::default();
    backends.stream.start(request(), Box::new(ear.clone())).unwrap();
    backends.stream.stop();
    relay.detach();
    attached(&relay);
    assert_eq!(ear.failures(), []);
}

#[test]
fn a_stream_the_agent_refused_to_start_is_not_restarted() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    let first = attached(&relay);
    first.stream.set_open_error(Some(CallError::PermissionDenied));
    let ear = Ear::default();
    assert!(backends.stream.start(request(), Box::new(ear.clone())).is_err());
    attached(&relay);
    assert_eq!(ear.failures(), []);
}

#[test]
fn the_display_watch_moves_to_the_new_agent_with_its_displays() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    let ear = Ear::default();
    backends.displays.watch(Box::new(ear.clone()));
    relay.detach();
    let second = attached(&relay);
    assert_eq!(second.displays.calls(), [DisplayCall::Watch]);
    assert_eq!(ear.displays(), [second.displays.displays()]);
    second.displays.set_displays(Vec::new());
    assert_eq!(ear.displays().last(), Some(&Vec::new()));
}

#[test]
fn the_system_watch_awake_hold_and_indicator_move_to_the_new_agent() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    let ear = Ear::default();
    backends.system.watch(Box::new(ear.clone()));
    backends.system.hold_awake(true);
    backends.system.set_indicator(Some(indicator()));
    relay.detach();
    let second = Fakes::default();
    second.system.set_state(locked());
    relay.attach(second.backends());
    assert_eq!(
        second.system.calls(),
        [
            SystemCall::Watch,
            SystemCall::HoldAwake(true),
            SystemCall::SetIndicator(Some(indicator()))
        ]
    );
    assert_eq!(ear.states(), [locked()]);
}

#[test]
fn a_new_agent_is_not_told_about_an_awake_hold_or_indicator_that_already_ended() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    backends.system.hold_awake(true);
    backends.system.set_indicator(Some(indicator()));
    backends.system.hold_awake(false);
    backends.system.set_indicator(None);
    assert_eq!(attached(&relay).system.calls(), []);
}

#[test]
fn sound_capture_restarts_on_the_new_agent_only_while_it_was_running() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    backends.audio.start(Box::new(Ear::default())).unwrap();
    assert_eq!(attached(&relay).audio.calls(), [AudioCall::Start]);
    backends.audio.stop();
    assert_eq!(attached(&relay).audio.calls(), []);
}

#[test]
fn the_clipboard_watch_and_the_viewer_promise_move_to_the_new_agent() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    let ear = Ear::default();
    backends.clipboard.watch(Box::new(ear.clone())).unwrap();
    backends
        .clipboard
        .promise(&[ClipboardFormat::Text], Box::new(ViewerText))
        .unwrap();
    let second = attached(&relay);
    assert_eq!(
        second.clipboard.calls(),
        [
            ClipboardCall::Watch,
            ClipboardCall::Promise(vec![ClipboardFormat::Text])
        ]
    );
    assert_eq!(
        second.clipboard.paste(ClipboardFormat::Text),
        Ok(ClipboardData::Text("from the viewer".to_owned()))
    );
    second
        .clipboard
        .copy(vec![ClipboardData::Html("<b>host</b>".to_owned())]);
    assert_eq!(ear.copies(), [vec![ClipboardFormat::Html]]);
}

#[test]
fn a_local_copy_retires_the_promise_so_the_next_agent_does_not_restore_it() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    let first = attached(&relay);
    backends.clipboard.watch(Box::new(Ear::default())).unwrap();
    backends
        .clipboard
        .promise(&[ClipboardFormat::Text], Box::new(ViewerText))
        .unwrap();
    first
        .clipboard
        .copy(vec![ClipboardData::Text("local".to_owned())]);
    let second = attached(&relay);
    assert_eq!(second.clipboard.calls(), [ClipboardCall::Watch]);
}

#[test]
fn a_write_from_the_viewer_retires_the_promise() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    backends
        .clipboard
        .promise(&[ClipboardFormat::Text], Box::new(ViewerText))
        .unwrap();
    backends
        .clipboard
        .write(&[ClipboardData::Text("pasted".to_owned())])
        .unwrap();
    assert_eq!(attached(&relay).clipboard.calls(), []);
}

#[test]
fn an_unwatched_clipboard_stays_unwatched_on_the_new_agent() {
    let relay = Relay::new();
    let mut backends = relay.backends();
    attached(&relay);
    backends.clipboard.watch(Box::new(Ear::default())).unwrap();
    backends.clipboard.unwatch();
    assert_eq!(attached(&relay).clipboard.calls(), []);
}

#[tokio::test]
async fn waiting_for_the_first_agent_ends_once_one_attaches() {
    let relay = Relay::new();
    let waiting = relay.until_first_agent();
    let mut waiting = std::pin::pin!(waiting);
    assert!(futures::poll!(waiting.as_mut()).is_pending());
    attached(&relay);
    waiting.await;
    relay.detach();
    relay.until_first_agent().await;
}
