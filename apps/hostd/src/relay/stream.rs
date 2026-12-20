use std::sync::Arc;

use openremote_media::{
    BackendFailure, CallError, CodecCaps, Rect, StreamBackend, StreamParams, StreamRequest, StreamSink,
};
use parking_lot::Mutex;

use super::{forward::Forward, seat::Seat};

#[derive(Default)]
pub(super) struct StreamSlot {
    agent: Seat<dyn StreamBackend>,
    running: Option<Arc<dyn StreamSink>>,
}

impl StreamSlot {
    pub(super) fn attach(&mut self, agent: Box<dyn StreamBackend>) {
        self.agent.seat(agent);
        if let Some(sink) = &self.running {
            sink.failed(BackendFailure::CaptureLost);
        }
    }

    pub(super) fn detach(&mut self) {
        self.agent.vacate();
    }
}

pub(super) struct RelayedStream(pub(super) Arc<Mutex<StreamSlot>>);

impl StreamBackend for RelayedStream {
    fn caps(&self) -> CodecCaps {
        self.0.lock().agent.ask(StreamBackend::caps)
    }

    fn prepare(&mut self, display: u32) -> Result<(), CallError> {
        self.0.lock().agent.call(|agent| agent.prepare(display))
    }

    fn start(
        &mut self,
        request: StreamRequest,
        sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        let sink: Arc<dyn StreamSink> = Arc::from(sink);
        let mut slot = self.0.lock();
        let params = slot
            .agent
            .call(|agent| agent.start(request, Forward::boxed(&sink)))?;
        slot.running = Some(sink);
        Ok(params)
    }

    fn stop(&mut self) {
        let mut slot = self.0.lock();
        slot.running = None;
        slot.agent.tell(StreamBackend::stop);
    }

    fn set_bitrate(&mut self, bps: u32) {
        self.0.lock().agent.tell(|agent| agent.set_bitrate(bps));
    }

    fn set_fps(&mut self, fps: u32) {
        self.0.lock().agent.tell(|agent| agent.set_fps(fps));
    }

    fn hold_encoding(&mut self, on: bool) {
        self.0.lock().agent.tell(|agent| agent.hold_encoding(on));
    }

    fn request_keyframe(&mut self) {
        self.0.lock().agent.tell(StreamBackend::request_keyframe);
    }

    fn reference_ltr(&mut self, frame: u32) {
        self.0.lock().agent.tell(|agent| agent.reference_ltr(frame));
    }

    fn capture_tiles(&mut self, rects: &[Rect]) {
        self.0.lock().agent.tell(|agent| agent.capture_tiles(rects));
    }
}
