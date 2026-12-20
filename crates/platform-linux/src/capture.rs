use std::sync::Arc;

use openremote_media::{ColorSpace, CursorShape, Rect, Size};

use crate::{error::LinuxError, frame::Pixels};

#[derive(Debug)]
pub(crate) struct Captured {
    pub(crate) pixels: Arc<Pixels>,
    pub(crate) at_us: u64,
    pub(crate) dirty: Vec<Rect>,
}

#[derive(Debug)]
pub(crate) enum CaptureEvent {
    Frame(Captured),
    CursorShape(CursorShape),
    CursorMoved { x: i32, y: i32, visible: bool },
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Screen {
    pub(crate) size: Size,
    pub(crate) color: ColorSpace,
}

pub(crate) type CaptureEvents = Arc<dyn Fn(CaptureEvent) + Send + Sync>;

pub(crate) trait CaptureSource: Send {
    fn screen(&self, display: u32) -> Option<Screen>;

    fn start(
        &mut self,
        display: u32,
        fps: u32,
        events: CaptureEvents,
    ) -> Result<Box<dyn Capture>, LinuxError>;
}

pub(crate) trait Capture: Send {
    fn set_fps(&mut self, fps: u32);
}
