use openremote_media::{
    Arrangement, AudioBackend, AudioSink, CallError, ClipboardBackend, ClipboardData, ClipboardFormat,
    ClipboardProvider, ClipboardSink, CodecCaps, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink,
    HostInput, IndicatorInfo, InputBackend, InputPolicy, Rect, StreamBackend, StreamParams, StreamRequest,
    StreamSink, SystemBackend, SystemSink, SystemState,
};

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoAudio;

impl AudioBackend for NoAudio {
    fn start(&mut self, _sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn stop(&mut self) {}
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoClipboard;

impl ClipboardBackend for NoClipboard {
    fn watch(&mut self, _sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn unwatch(&mut self) {}

    fn read(&mut self, _format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        Err(CallError::Unsupported)
    }

    fn promise(
        &mut self,
        _formats: &[ClipboardFormat],
        _provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn write(&mut self, _items: &[ClipboardData]) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoStream;

impl StreamBackend for NoStream {
    fn caps(&self) -> CodecCaps {
        CodecCaps::default()
    }

    fn prepare(&mut self, _display: u32) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn start(
        &mut self,
        _request: StreamRequest,
        _sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        Err(CallError::Unsupported)
    }

    fn stop(&mut self) {}

    fn set_bitrate(&mut self, _bps: u32) {}

    fn set_fps(&mut self, _fps: u32) {}

    fn hold_encoding(&mut self, _on: bool) {}

    fn request_keyframe(&mut self) {}

    fn reference_ltr(&mut self, _frame: u32) {}

    fn capture_tiles(&mut self, _rects: &[Rect]) {}
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoInput;

impl InputBackend for NoInput {
    fn policy(&self) -> InputPolicy {
        InputPolicy::default()
    }

    fn inject(&mut self, _input: &HostInput) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn type_text(&mut self, _text: &str) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn release_all(&mut self) {}

    fn secure_attention(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoDisplays;

impl DisplayBackend for NoDisplays {
    fn displays(&self) -> Vec<DisplayInfo> {
        Vec::new()
    }

    fn watch(&mut self, _sink: Box<dyn DisplaySink>) {}

    fn set_mode(&mut self, _id: u32, _mode: DisplayMode) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn create_virtual(&mut self, _mode: DisplayMode) -> Result<u32, CallError> {
        Err(CallError::Unsupported)
    }

    fn resize_virtual(&mut self, _id: u32, _mode: DisplayMode) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn destroy_virtual(&mut self, _id: u32) {}

    fn snapshot(&self) -> Arrangement {
        Arrangement::default()
    }

    fn restore(&mut self, _arrangement: &Arrangement) -> Result<(), CallError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoSystem;

impl SystemBackend for NoSystem {
    fn state(&self) -> SystemState {
        SystemState::default()
    }

    fn watch(&mut self, _sink: Box<dyn SystemSink>) {}

    fn lock_screen(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn hold_awake(&mut self, _on: bool) {}

    fn set_indicator(&mut self, _indicator: Option<IndicatorInfo>) {}
}
