use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use openremote_media::{ColorSpace, Point, Size};
use openremote_proto::StateMachine;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        randr::{ConnectionExt as _, NotifyMask},
        xfixes::{ConnectionExt as _, CursorNotifyMask},
        xproto::{ConnectionExt as _, EventMask},
    },
    rust_connection::RustConnection,
};

use super::{
    connection::{Session, failed},
    grab::{DamageTracker, Grabber, dirty_rects},
    monitors::{self, Monitor},
    pacing::{Pacer, PacerAction, PacerEvent},
};
use crate::{
    capture::{Capture, CaptureEvent, CaptureEvents, CaptureSource, Captured, Screen},
    clock::monotonic_us,
    cursor::{Bitmap, ByteOrder},
    damage::Damage,
    error::LinuxError,
    frame::Pixels,
};

pub(super) struct X11Capture {
    session: Session,
}

impl X11Capture {
    pub(super) fn new() -> Result<Self, LinuxError> {
        let session = Session::open(EventMask::NO_EVENT)?;
        session.require("RANDR")?;
        session
            .conn
            .randr_query_version(1, 5)
            .map_err(failed("asking for RandR"))?
            .reply()
            .map_err(failed("asking for RandR"))?;
        Ok(Self { session })
    }
}

impl CaptureSource for X11Capture {
    fn screen(&self, display: u32) -> Option<Screen> {
        let monitor = monitors::find(&self.session.conn, self.session.root, display).ok()??;
        Some(Screen {
            size: Size::new(monitor.region.w, monitor.region.h),
            color: ColorSpace::Srgb,
        })
    }

    fn start(
        &mut self,
        display: u32,
        fps: u32,
        events: CaptureEvents,
    ) -> Result<Box<dyn Capture>, LinuxError> {
        let monitor = monitors::find(&self.session.conn, self.session.root, display)?
            .ok_or(LinuxError::Unavailable("the requested display"))?;
        let worker = Worker::new(monitor)?;
        let fps = Arc::new(AtomicU32::new(fps));
        let stop = Arc::new(AtomicBool::new(false));
        let join = std::thread::Builder::new()
            .name("x11-capture".to_owned())
            .spawn({
                let (fps, stop) = (Arc::clone(&fps), Arc::clone(&stop));
                move || run(worker, &fps, &stop, &events)
            })?;
        Ok(Box::new(RunningCapture {
            fps,
            stop,
            join: Some(join),
        }))
    }
}

struct RunningCapture {
    fps: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Capture for RunningCapture {
    fn set_fps(&mut self, fps: u32) {
        self.fps.store(fps, Ordering::Release);
    }
}

impl Drop for RunningCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take()
            && join.join().is_err()
        {
            tracing::warn!("the X11 capture thread panicked");
        }
    }
}

fn run(mut worker: Worker, fps: &AtomicU32, stop: &AtomicBool, events: &CaptureEvents) {
    crate::rtkit::raise_current_thread();
    let mut current_fps = fps.load(Ordering::Acquire);
    let mut pacer = Pacer::new(current_fps);
    let mut actions = Vec::new();
    worker.send_cursor_shape(events);
    while !stop.load(Ordering::Acquire) {
        let now = monotonic_us();
        let deadline = pacer.next_deadline().unwrap_or(now);
        if deadline > now {
            std::thread::sleep(Duration::from_micros(deadline - now));
        }
        let now = monotonic_us();
        let wanted_fps = fps.load(Ordering::Acquire);
        if wanted_fps != current_fps {
            current_fps = wanted_fps;
            pacer.handle(now, PacerEvent::FpsChanged(wanted_fps), &mut actions);
        }
        let seen = match worker.drain() {
            Ok(seen) => seen,
            Err(error) => {
                tracing::warn!(%error, "the X11 capture lost its connection");
                events(CaptureEvent::Stopped);
                return;
            }
        };
        if seen.layout_changed {
            match worker.follow_layout() {
                Ok(Followed::Same) => {}
                Ok(Followed::Resized) => pacer.handle(now, PacerEvent::Damaged, &mut actions),
                Ok(Followed::Gone) | Err(_) => {
                    events(CaptureEvent::Stopped);
                    return;
                }
            }
        }
        if seen.damaged {
            pacer.handle(now, PacerEvent::Damaged, &mut actions);
        }
        if seen.cursor_changed {
            worker.send_cursor_shape(events);
        }
        actions.clear();
        pacer.handle(now, PacerEvent::Tick, &mut actions);
        for action in actions.drain(..) {
            match action {
                PacerAction::PollPointer => worker.send_pointer(events),
                PacerAction::Capture => worker.send_frame(events),
            }
        }
    }
}

#[derive(Debug, Default)]
struct Seen {
    damaged: bool,
    cursor_changed: bool,
    layout_changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Followed {
    Same,
    Resized,
    Gone,
}

struct Worker {
    session: Session,
    monitor: Monitor,
    grabber: Grabber,
    damage: DamageTracker,
    scale_milli: u32,
    whole_frame: bool,
    last_pointer: Option<(i32, i32, bool)>,
}

impl Worker {
    fn new(monitor: Monitor) -> Result<Self, LinuxError> {
        let session = Session::open(EventMask::NO_EVENT)?;
        for extension in ["RANDR", "DAMAGE", "XFIXES"] {
            session.require(extension)?;
        }
        let what = "preparing the capture";
        let conn = &session.conn;
        conn.randr_query_version(1, 5)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?;
        conn.randr_select_input(
            session.root,
            NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE | NotifyMask::OUTPUT_CHANGE,
        )
        .map_err(failed(what))?;
        let damage = DamageTracker::new(conn, session.root)?;
        conn.xfixes_select_cursor_input(session.root, CursorNotifyMask::DISPLAY_CURSOR)
            .map_err(failed(what))?;
        let grabber = Grabber::new(conn, session.root)?;
        let scale_milli = monitors::scale_milli(conn, session.root);
        conn.flush().map_err(failed(what))?;
        Ok(Self {
            session,
            monitor,
            grabber,
            damage,
            scale_milli,
            whole_frame: true,
            last_pointer: None,
        })
    }

    fn conn(&self) -> &RustConnection {
        &self.session.conn
    }

    fn drain(&self) -> Result<Seen, LinuxError> {
        let mut seen = Seen::default();
        while let Some(event) = self.conn().poll_for_event().map_err(failed("reading X events"))? {
            match event {
                Event::DamageNotify(_) => seen.damaged = true,
                Event::XfixesCursorNotify(_) => seen.cursor_changed = true,
                Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => seen.layout_changed = true,
                _ => {}
            }
        }
        Ok(seen)
    }

    fn follow_layout(&mut self) -> Result<Followed, LinuxError> {
        let Some(current) = monitors::find(self.conn(), self.session.root, self.monitor.id())? else {
            return Ok(Followed::Gone);
        };
        let moved_or_resized = current.region != self.monitor.region;
        self.monitor = current;
        self.whole_frame |= moved_or_resized;
        self.scale_milli = monitors::scale_milli(self.conn(), self.session.root);
        Ok(if moved_or_resized {
            Followed::Resized
        } else {
            Followed::Same
        })
    }

    fn size(&self) -> Size {
        Size::new(self.monitor.region.w, self.monitor.region.h)
    }

    fn send_frame(&mut self, events: &CaptureEvents) {
        let damaged = match self.damage.take(self.session.conn.as_ref()) {
            Ok(rects) => rects,
            Err(error) => {
                tracing::warn!(%error, "could not read the damaged area");
                return;
            }
        };
        let region = self.monitor.region;
        let dirty = if std::mem::take(&mut self.whole_frame) {
            Damage::Unknown.rects(self.size())
        } else {
            dirty_rects(&damaged, region, self.size())
        };
        if dirty.is_empty() {
            return;
        }
        match self.grabber.grab(&self.session.conn, region) {
            Ok(memory) => events(CaptureEvent::Frame(Captured {
                pixels: Arc::new(Pixels::Memory(memory)),
                at_us: monotonic_us(),
                dirty,
            })),
            Err(error) => {
                tracing::warn!(%error, "could not capture the screen");
                self.whole_frame = true;
            }
        }
    }

    fn send_pointer(&mut self, events: &CaptureEvents) {
        let Some(reply) = self
            .conn()
            .query_pointer(self.session.root)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
        else {
            return;
        };
        let region = self.monitor.region;
        let (x, y) = (i32::from(reply.root_x), i32::from(reply.root_y));
        let pointer = (
            x - region.x,
            y - region.y,
            region.contains(f64::from(x), f64::from(y)),
        );
        if self.last_pointer.replace(pointer) != Some(pointer) {
            events(CaptureEvent::CursorMoved {
                x: pointer.0,
                y: pointer.1,
                visible: pointer.2,
            });
        }
    }

    fn send_cursor_shape(&self, events: &CaptureEvents) {
        let Some(image) = self
            .conn()
            .xfixes_get_cursor_image()
            .ok()
            .and_then(|cookie| cookie.reply().ok())
        else {
            return;
        };
        let pixels = premultiplied_bytes(&image.cursor_image);
        let bitmap = Bitmap {
            width: u32::from(image.width),
            height: u32::from(image.height),
            stride: usize::from(image.width) * 4,
            pixels: &pixels,
            order: ByteOrder::Bgra,
        };
        let hotspot = Point {
            x: i32::from(image.xhot),
            y: i32::from(image.yhot),
        };
        if let Some(shape) = crate::cursor::shape(&bitmap, hotspot, self.scale_milli) {
            events(CaptureEvent::CursorShape(shape));
        } else {
            tracing::debug!("skipping a cursor image that could not be converted");
        }
    }
}

pub(super) fn premultiplied_bytes(argb: &[u32]) -> Vec<u8> {
    argb.iter().flat_map(|pixel| pixel.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xfixes_cursor_pixels_become_bgra_bytes() {
        assert_eq!(
            premultiplied_bytes(&[0x80_40_20_10, 0xff_00_00_ff]),
            [0x10, 0x20, 0x40, 0x80, 0xff, 0, 0, 0xff]
        );
        assert_eq!(premultiplied_bytes(&[]), Vec::<u8>::new());
    }
}
