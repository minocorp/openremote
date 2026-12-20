use std::{
    sync::{Arc, mpsc::Receiver, mpsc::RecvTimeoutError},
    time::Duration,
};

use openremote_media::{ColorSpace, Rect};
use openremote_proto::StateMachine;

use super::{
    kms::{Card, Target},
    machine::{Action, CaptureMachine, Event},
    view::View,
    worker::{Control, Worker},
};
use crate::{
    capture::{Capture, CaptureEvent, CaptureEvents, CaptureSource, Captured, Screen},
    clock::monotonic_us,
    error::LinuxError,
    frame::Pixels,
};

#[derive(Debug)]
pub(crate) struct KmsSource {
    view: Arc<View>,
}

impl KmsSource {
    pub(crate) fn new(view: Arc<View>) -> Self {
        Self { view }
    }
}

impl CaptureSource for KmsSource {
    fn screen(&self, display: u32) -> Option<Screen> {
        self.view
            .displays()
            .into_iter()
            .find(|candidate| candidate.id == display && candidate.capturable)
            .map(|shown| Screen {
                size: shown.size,
                color: ColorSpace::Srgb,
            })
    }

    fn start(
        &mut self,
        display: u32,
        fps: u32,
        events: CaptureEvents,
    ) -> Result<Box<dyn Capture>, LinuxError> {
        let target = self
            .view
            .target(display)
            .ok_or(LinuxError::Unavailable("this display"))?;
        let view = Arc::clone(&self.view);
        let worker = Worker::spawn("openremote-kms", move |inbox| {
            crate::rtkit::raise_current_thread();
            if let Ok(card) = view.card() {
                run(card, &target, fps, &events, &inbox);
            }
        })?;
        Ok(Box::new(KmsCapture { worker }))
    }
}

#[derive(Debug)]
struct KmsCapture {
    worker: Worker,
}

impl Capture for KmsCapture {
    fn set_fps(&mut self, fps: u32) {
        self.worker.send(Control::Fps(fps));
    }
}

fn run(card: &Card, target: &Target, fps: u32, events: &CaptureEvents, inbox: &Receiver<Control>) {
    let mut machine = CaptureMachine::new(fps);
    let mut actions = Vec::new();
    let mut pixels: Option<Arc<Pixels>> = None;
    while let Some(due_us) = machine.next_deadline() {
        let now_us = monotonic_us();
        if due_us > now_us {
            match inbox.recv_timeout(Duration::from_micros(due_us - now_us)) {
                Ok(Control::Fps(fps)) => {
                    machine.handle(monotonic_us(), Event::SetFps(fps), &mut actions);
                    continue;
                }
                Ok(Control::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        let at_us = monotonic_us();
        machine.handle(at_us, Event::Observed(card.observe(target)), &mut actions);
        for action in actions.drain(..) {
            match action {
                Action::Frame {
                    framebuffer,
                    new_buffer,
                } => {
                    if new_buffer || pixels.is_none() {
                        match card.export(framebuffer) {
                            Ok(exported) => pixels = Some(Arc::new(exported)),
                            Err(error) => {
                                tracing::warn!(%error, "exporting the scanout buffer failed");
                                events(CaptureEvent::Stopped);
                                return;
                            }
                        }
                    }
                    if let Some(current) = &pixels {
                        let size = current.size();
                        events(CaptureEvent::Frame(Captured {
                            pixels: Arc::clone(current),
                            at_us,
                            dirty: vec![Rect::new(0, 0, size.w, size.h)],
                        }));
                    }
                }
                Action::CursorShape => match card.cursor_shape(target) {
                    Ok(shape) => events(CaptureEvent::CursorShape(shape)),
                    Err(error) => tracing::debug!(%error, "the cursor image cannot be read"),
                },
                Action::CursorMoved { point, visible } => events(CaptureEvent::CursorMoved {
                    x: point.x,
                    y: point.y,
                    visible,
                }),
                Action::Stopped => events(CaptureEvent::Stopped),
            }
        }
    }
}
