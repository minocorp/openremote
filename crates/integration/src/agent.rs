use openremote_media::remote::{Endpoint, Handle};
use openremote_media::{
    AudioBackend, AudioSink, CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider,
    ClipboardSink, CodecCaps, DisplayBackend, Rect, StreamBackend, StreamParams, StreamRequest, StreamSink,
    SystemBackend, SystemSink, audio_backend_remote, clipboard_backend_remote, display_backend_remote,
    input_backend_remote, stream_backend_remote, system_backend_remote,
};
use openremote_testkit::{FakeAudio, FakeClipboard, FakeDisplays, FakeInput, FakeStream, FakeSystem};

const FRAME_US: u64 = 16_667;
const AUDIO_US: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentRoots {
    pub stream: Handle,
    pub input: Handle,
    pub displays: Handle,
    pub audio: Handle,
    pub clipboard: Handle,
    pub system: Handle,
}

impl AgentRoots {
    pub fn from_handles(handles: &[Handle]) -> Option<Self> {
        let &[stream, input, displays, audio, clipboard, system] = handles else {
            return None;
        };
        Some(Self {
            stream,
            input,
            displays,
            audio,
            clipboard,
            system,
        })
    }

    pub fn handles(self) -> Vec<Handle> {
        vec![
            self.stream,
            self.input,
            self.displays,
            self.audio,
            self.clipboard,
            self.system,
        ]
    }
}

pub fn export_fakes(endpoint: &Endpoint) -> AgentRoots {
    AgentRoots {
        stream: endpoint.export(stream_backend_remote::servant(Box::new(FrameOnDemand::default()))),
        input: endpoint.export(input_backend_remote::servant(Box::new(FakeInput::default()))),
        displays: endpoint.export(display_backend_remote::servant(Box::new(
            AnnouncingDisplays::default(),
        ))),
        audio: endpoint.export(audio_backend_remote::servant(Box::new(OneBufferAudio::default()))),
        clipboard: endpoint.export(clipboard_backend_remote::servant(Box::new(
            PastingClipboard::default(),
        ))),
        system: endpoint.export(system_backend_remote::servant(Box::new(EndingSystem::default()))),
    }
}

#[derive(Debug, Default)]
struct FrameOnDemand {
    fake: FakeStream,
    now_us: u64,
}

impl FrameOnDemand {
    fn next_frame(&mut self) {
        self.fake.tick(self.now_us);
        self.now_us += FRAME_US;
    }
}

impl StreamBackend for FrameOnDemand {
    fn caps(&self) -> CodecCaps {
        self.fake.caps()
    }

    fn prepare(&mut self, display: u32) -> Result<(), CallError> {
        self.fake.prepare(display)
    }

    fn start(
        &mut self,
        request: StreamRequest,
        sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        let params = self.fake.start(request, sink)?;
        self.next_frame();
        Ok(params)
    }

    fn stop(&mut self) {
        self.fake.stop();
    }

    fn set_bitrate(&mut self, bps: u32) {
        self.fake.set_bitrate(bps);
    }

    fn set_fps(&mut self, fps: u32) {
        self.fake.set_fps(fps);
    }

    fn hold_encoding(&mut self, on: bool) {
        self.fake.hold_encoding(on);
    }

    fn request_keyframe(&mut self) {
        self.fake.request_keyframe();
        self.next_frame();
    }

    fn reference_ltr(&mut self, frame: u32) {
        self.fake.reference_ltr(frame);
    }

    fn capture_tiles(&mut self, rects: &[Rect]) {
        self.fake.capture_tiles(rects);
        self.next_frame();
    }
}

#[derive(Debug, Default)]
struct AnnouncingDisplays {
    fake: FakeDisplays,
}

impl DisplayBackend for AnnouncingDisplays {
    fn displays(&self) -> Vec<openremote_media::DisplayInfo> {
        self.fake.displays()
    }

    fn watch(&mut self, sink: Box<dyn openremote_media::DisplaySink>) {
        self.fake.watch(sink);
        self.fake.announce();
    }

    fn set_mode(&mut self, id: u32, mode: openremote_media::DisplayMode) -> Result<(), CallError> {
        self.fake.set_mode(id, mode)
    }

    fn create_virtual(&mut self, mode: openremote_media::DisplayMode) -> Result<u32, CallError> {
        self.fake.create_virtual(mode)
    }

    fn resize_virtual(&mut self, id: u32, mode: openremote_media::DisplayMode) -> Result<(), CallError> {
        self.fake.resize_virtual(id, mode)
    }

    fn destroy_virtual(&mut self, id: u32) {
        self.fake.destroy_virtual(id);
    }

    fn snapshot(&self) -> openremote_media::Arrangement {
        self.fake.snapshot()
    }

    fn restore(&mut self, arrangement: &openremote_media::Arrangement) -> Result<(), CallError> {
        self.fake.restore(arrangement)
    }
}

#[derive(Debug, Default)]
struct OneBufferAudio {
    fake: FakeAudio,
    now_us: u64,
}

impl AudioBackend for OneBufferAudio {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        self.fake.start(sink)?;
        self.now_us += AUDIO_US;
        self.fake.tick(self.now_us);
        Ok(())
    }

    fn stop(&mut self) {
        self.fake.stop();
    }
}

#[derive(Debug, Default)]
struct PastingClipboard {
    fake: FakeClipboard,
}

impl ClipboardBackend for PastingClipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        self.fake.watch(sink)
    }

    fn unwatch(&mut self) {
        self.fake.unwatch();
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.fake.paste(format)
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        self.fake.promise(formats, provider)
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        self.fake.copy(items.to_vec());
        Ok(())
    }
}

#[derive(Debug, Default)]
struct EndingSystem {
    fake: FakeSystem,
}

impl SystemBackend for EndingSystem {
    fn state(&self) -> openremote_media::SystemState {
        self.fake.state()
    }

    fn watch(&mut self, sink: Box<dyn SystemSink>) {
        self.fake.watch(sink);
        self.fake.request_end();
    }

    fn lock_screen(&mut self) -> Result<(), CallError> {
        self.fake.lock_screen()
    }

    fn hold_awake(&mut self, on: bool) {
        self.fake.hold_awake(on);
    }

    fn set_indicator(&mut self, indicator: Option<openremote_media::IndicatorInfo>) {
        self.fake.set_indicator(indicator);
    }
}
