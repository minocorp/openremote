use std::sync::Arc;

use openremote_media::{
    AudioSink, BackendFailure, CallError, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
    CursorPosition, CursorShape, DisplayInfo, DisplaySink, EncodedFrame, Rect, RefineTile, StreamSink,
    SystemSink, SystemState,
};

pub(crate) struct Forward<S: ?Sized>(pub(crate) Arc<S>);

impl<S: ?Sized> Forward<S> {
    pub(crate) fn boxed(sink: &Arc<S>) -> Box<Self> {
        Box::new(Self(Arc::clone(sink)))
    }
}

impl<S: StreamSink + ?Sized> StreamSink for Forward<S> {
    fn frame(&self, frame: EncodedFrame) {
        self.0.frame(frame);
    }

    fn dirty(&self, frame: u32, rects: &[Rect]) {
        self.0.dirty(frame, rects);
    }

    fn cursor_shape(&self, shape: CursorShape) {
        self.0.cursor_shape(shape);
    }

    fn cursor_position(&self, position: CursorPosition) {
        self.0.cursor_position(position);
    }

    fn tiles(&self, frame: u32, tiles: Vec<RefineTile>) {
        self.0.tiles(frame, tiles);
    }

    fn failed(&self, failure: BackendFailure) {
        self.0.failed(failure);
    }
}

impl<S: DisplaySink + ?Sized> DisplaySink for Forward<S> {
    fn changed(&self, displays: Vec<DisplayInfo>) {
        self.0.changed(displays);
    }
}

impl<S: AudioSink + ?Sized> AudioSink for Forward<S> {
    fn pcm(&self, capture_us: u64, samples: &[f32]) {
        self.0.pcm(capture_us, samples);
    }
}

impl<S: ClipboardSink + ?Sized> ClipboardSink for Forward<S> {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        self.0.changed(formats);
    }
}

impl<S: ClipboardProvider + ?Sized> ClipboardProvider for Forward<S> {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.0.provide(format)
    }
}

impl<S: SystemSink + ?Sized> SystemSink for Forward<S> {
    fn changed(&self, state: SystemState) {
        self.0.changed(state);
    }

    fn end_requested(&self) {
        self.0.end_requested();
    }
}
