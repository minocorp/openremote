use bytes::Bytes;

use crate::types::{CallError, EncodedFrame, Rect, RefineTile, Size, StreamParams};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    pub handle: usize,
    pub size: Size,
    pub scale_milli: u32,
}

pub trait PresenterFactory: Send + Sync {
    fn create(&self, surface: Surface, sink: Box<dyn PresenterSink>)
    -> Result<Box<dyn Presenter>, CallError>;
}

pub trait PresenterSink: Send + Sync {
    fn failed(&self, error: CallError);
    fn request_keyframe(&self);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PresentStats {
    pub decode_us_p50: u32,
    pub present_us_p50: u32,
    pub frames_shown: u32,
    pub frames_superseded: u32,
    pub decode_backlog_max: u32,
}

pub trait Presenter: Send {
    fn configure(&mut self, params: &StreamParams) -> Result<(), CallError>;
    fn submit(&mut self, frame: EncodedFrame);
    fn refine(&mut self, tile: RefineTile);
    fn invalidate(&mut self, rects: &[Rect]);
    fn resize(&mut self, size: Size, scale_milli: u32);
    fn thumbnail(&mut self, max_edge: u32) -> Option<Bytes>;

    fn take_stats(&mut self) -> PresentStats {
        PresentStats::default()
    }
}

pub trait AudioOutputFactory: Send + Sync {
    fn open(&self) -> Result<Box<dyn AudioOutput>, CallError>;
}

pub trait AudioOutput: Send {
    fn play(&mut self, samples: &[f32]);
}
