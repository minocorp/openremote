use crate::types::{
    Arrangement, BackendFailure, CallError, ClipboardData, ClipboardFormat, CodecCaps, CursorPosition,
    CursorShape, DisplayInfo, DisplayMode, EncodedFrame, HostInput, IndicatorInfo, InputPolicy, Rect,
    RefineTile, StreamParams, StreamRequest, SystemState,
};

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait StreamBackend: Send {
    fn caps(&self) -> CodecCaps;
    fn prepare(&mut self, display: u32) -> Result<(), CallError>;
    fn start(&mut self, request: StreamRequest, sink: Box<dyn StreamSink>)
    -> Result<StreamParams, CallError>;
    fn stop(&mut self);
    fn set_bitrate(&mut self, bps: u32);
    fn set_fps(&mut self, fps: u32);
    fn hold_encoding(&mut self, on: bool);
    fn request_keyframe(&mut self);
    fn reference_ltr(&mut self, frame: u32);
    fn capture_tiles(&mut self, rects: &[Rect]);
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait InputBackend: Send {
    fn policy(&self) -> InputPolicy;
    fn inject(&mut self, input: &HostInput) -> Result<(), CallError>;
    fn type_text(&mut self, text: &str) -> Result<(), CallError>;
    fn release_all(&mut self);
    fn secure_attention(&mut self) -> Result<(), CallError>;
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait DisplayBackend: Send {
    fn displays(&self) -> Vec<DisplayInfo>;
    fn watch(&mut self, sink: Box<dyn DisplaySink>);
    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError>;
    fn create_virtual(&mut self, mode: DisplayMode) -> Result<u32, CallError>;
    fn resize_virtual(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError>;
    fn destroy_virtual(&mut self, id: u32);
    fn snapshot(&self) -> Arrangement;
    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError>;
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait AudioBackend: Send {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError>;
    fn stop(&mut self);
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait ClipboardBackend: Send {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError>;
    fn unwatch(&mut self);
    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError>;
    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError>;
    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError>;
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait SystemBackend: Send {
    fn state(&self) -> SystemState;
    fn watch(&mut self, sink: Box<dyn SystemSink>);
    fn lock_screen(&mut self) -> Result<(), CallError>;
    fn hold_awake(&mut self, on: bool);
    fn set_indicator(&mut self, indicator: Option<IndicatorInfo>);
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait StreamSink: Send + Sync {
    fn frame(&self, frame: EncodedFrame);
    fn dirty(&self, frame: u32, rects: &[Rect]);
    fn cursor_shape(&self, shape: CursorShape);
    fn cursor_position(&self, position: CursorPosition);
    fn tiles(&self, frame: u32, tiles: Vec<RefineTile>);
    fn failed(&self, failure: BackendFailure);
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait DisplaySink: Send + Sync {
    fn changed(&self, displays: Vec<DisplayInfo>);
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait AudioSink: Send + Sync {
    fn pcm(&self, capture_us: u64, samples: &[f32]);
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait ClipboardSink: Send + Sync {
    fn changed(&self, formats: Vec<ClipboardFormat>);
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait ClipboardProvider: Send + Sync {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError>;
}

#[cfg_attr(feature = "remote", openremote_remote::remote)]
pub trait SystemSink: Send + Sync {
    fn changed(&self, state: SystemState);
    fn end_requested(&self);
}
