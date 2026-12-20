use std::sync::Arc;

use openremote_media::{
    AudioSink, BackendFailure, CallError, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
    CursorPosition, CursorShape, DisplayInfo, DisplaySink, EncodedFrame, Rect, RefineTile, StreamSink,
    SystemSink, SystemState,
};
use parking_lot::Mutex;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Seen {
    Frame(EncodedFrame),
    Dirty(u32, Vec<Rect>),
    CursorShape(CursorShape),
    CursorPosition(CursorPosition),
    Tiles(u32, Vec<RefineTile>),
    Failed(BackendFailure),
    Displays(Vec<DisplayInfo>),
    Pcm { capture_us: u64, samples: usize },
    Clipboard(Vec<ClipboardFormat>),
    System(SystemState),
    EndRequested,
    Provided(ClipboardFormat),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Witness {
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Witness {
    pub(crate) fn take(&self) -> Vec<Seen> {
        std::mem::take(&mut *self.seen.lock())
    }

    pub(crate) fn frames(&self) -> Vec<EncodedFrame> {
        self.take()
            .into_iter()
            .filter_map(|seen| match seen {
                Seen::Frame(frame) => Some(frame),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn boxed(&self) -> Box<Self> {
        Box::new(self.clone())
    }

    fn push(&self, seen: Seen) {
        self.seen.lock().push(seen);
    }
}

impl StreamSink for Witness {
    fn frame(&self, frame: EncodedFrame) {
        self.push(Seen::Frame(frame));
    }

    fn dirty(&self, frame: u32, rects: &[Rect]) {
        self.push(Seen::Dirty(frame, rects.to_vec()));
    }

    fn cursor_shape(&self, shape: CursorShape) {
        self.push(Seen::CursorShape(shape));
    }

    fn cursor_position(&self, position: CursorPosition) {
        self.push(Seen::CursorPosition(position));
    }

    fn tiles(&self, frame: u32, tiles: Vec<RefineTile>) {
        self.push(Seen::Tiles(frame, tiles));
    }

    fn failed(&self, failure: BackendFailure) {
        self.push(Seen::Failed(failure));
    }
}

impl DisplaySink for Witness {
    fn changed(&self, displays: Vec<DisplayInfo>) {
        self.push(Seen::Displays(displays));
    }
}

impl AudioSink for Witness {
    fn pcm(&self, capture_us: u64, samples: &[f32]) {
        self.push(Seen::Pcm {
            capture_us,
            samples: samples.len(),
        });
    }
}

impl ClipboardSink for Witness {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        self.push(Seen::Clipboard(formats));
    }
}

impl ClipboardProvider for Witness {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.push(Seen::Provided(format));
        Ok(ClipboardData::Text("from the viewer".to_owned()))
    }
}

impl SystemSink for Witness {
    fn changed(&self, state: SystemState) {
        self.push(Seen::System(state));
    }

    fn end_requested(&self) {
        self.push(Seen::EndRequested);
    }
}
