use std::{thread, time::Duration};

use openremote_media::{CursorPosition, CursorShape, Point, Rect, Size};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use super::{
    duplication::{Duplication, HeldFrame},
    graphics::GraphicsCapture,
    output::DisplayOutput,
    policy::{AfterDuplicationFailed, after_duplication_failed, is_access_lost, is_unsupported},
    pool::TexturePool,
    scaler::{Scaler, texture_size},
    system_cursor::{Placement, SystemCursor},
};
use crate::{
    clock::ticks_to_us,
    error::WindowsError,
    gpu::Gpu,
    host::{
        cursor::position,
        dirty::{stream_rects, whole},
        encode::CapturedFrame,
        visibility::CaptureVisibility,
    },
    win::{
        clock::{monotonic_us, performance_ticks_to_us},
        desktop::Desktop,
    },
};

const RETRY_PAUSE: Duration = Duration::from_millis(100);
const SYSTEM_TIME_TICKS_PER_SECOND: i64 = 10_000_000;

#[derive(Debug, Default)]
pub(crate) struct Captured {
    pub(crate) frame: Option<CapturedFrame>,
    pub(crate) dirty: Vec<Rect>,
    pub(crate) shape: Option<CursorShape>,
    pub(crate) position: Option<CursorPosition>,
}

#[derive(Debug)]
enum Source {
    Duplication(Duplication),
    Graphics(GraphicsCapture, SystemCursor),
}

#[derive(Debug)]
pub(crate) struct ScreenCapture {
    gpu: Gpu,
    output: DisplayOutput,
    source: Source,
    scaler: Scaler,
    pool: TexturePool,
    visibility: CaptureVisibility,
    scale_milli: u32,
    skipped: Vec<Rect>,
    desktop: Option<Desktop>,
}

impl ScreenCapture {
    pub(crate) fn open(
        gpu: &Gpu,
        output: DisplayOutput,
        stream: Size,
        visibility: CaptureVisibility,
    ) -> Result<Self, WindowsError> {
        let desktop = attach_to_input_desktop();
        let source = open_source(gpu, &output, &visibility)?;
        Ok(Self {
            gpu: gpu.clone(),
            scale_milli: output.scale_milli(),
            output,
            source,
            scaler: Scaler::new(gpu)?,
            pool: TexturePool::new(gpu, stream)?,
            visibility,
            skipped: Vec::new(),
            desktop,
        })
    }

    pub(crate) const fn display(&self) -> u32 {
        self.output.display
    }

    pub(crate) fn next(&mut self, timeout: Duration) -> Result<Captured, WindowsError> {
        match self.next_from_source(timeout) {
            Err(WindowsError::Os { code, .. }) if is_access_lost(code) => {
                self.reopen()?;
                Ok(Captured::default())
            }
            captured => captured,
        }
    }

    fn reopen(&mut self) -> Result<(), WindowsError> {
        self.desktop = attach_to_input_desktop();
        self.source = open_source(&self.gpu, &self.output, &self.visibility)?;
        self.skipped.push(whole(self.pool.size()));
        Ok(())
    }

    fn next_from_source(&mut self, timeout: Duration) -> Result<Captured, WindowsError> {
        let placement = Placement {
            display: self.output.display,
            origin: self.output.origin,
            size: self.output.size,
            scale_milli: self.scale_milli,
        };
        match &mut self.source {
            Source::Duplication(duplication) => {
                let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
                let Some(held) = duplication.acquire(millis, placement.scale_milli)? else {
                    return Ok(Captured::default());
                };
                let pipeline = Pipeline {
                    gpu: &self.gpu,
                    scaler: &mut self.scaler,
                    pool: &mut self.pool,
                    skipped: &mut self.skipped,
                };
                pipeline.deliver_duplicated(&held, placement)
            }
            Source::Graphics(capture, cursor) => {
                let (shape, position) = cursor.poll(placement);
                let mut captured = Captured {
                    shape,
                    position,
                    ..Captured::default()
                };
                if let Some(frame) = capture.acquire(timeout)? {
                    let capture_us = match ticks_to_us(frame.system_ticks, SYSTEM_TIME_TICKS_PER_SECOND) {
                        0 => monotonic_us(),
                        us => us,
                    };
                    let full = [whole(self.pool.size())];
                    let pipeline = Pipeline {
                        gpu: &self.gpu,
                        scaler: &mut self.scaler,
                        pool: &mut self.pool,
                        skipped: &mut self.skipped,
                    };
                    pipeline.publish(&frame.texture, &full, capture_us, &mut captured)?;
                }
                Ok(captured)
            }
        }
    }
}

struct Pipeline<'a> {
    gpu: &'a Gpu,
    scaler: &'a mut Scaler,
    pool: &'a mut TexturePool,
    skipped: &'a mut Vec<Rect>,
}

impl Pipeline<'_> {
    fn deliver_duplicated(
        self,
        held: &HeldFrame<'_>,
        placement: Placement,
    ) -> Result<Captured, WindowsError> {
        let mut captured = Captured {
            position: held.pointer.map(|pointer| {
                position(
                    placement.display,
                    pointer.at,
                    Point::default(),
                    placement.size,
                    pointer.visible,
                )
            }),
            shape: held.shape.clone(),
            ..Captured::default()
        };
        let Some(texture) = &held.texture else {
            return Ok(captured);
        };
        let desktop = texture_size(texture);
        let stream = self.pool.size();
        let dirty = held.dirty.as_ref().map_or_else(
            || vec![whole(stream)],
            |rects| stream_rects(desktop, stream, rects),
        );
        let capture_us = match performance_ticks_to_us(held.present_ticks) {
            0 => monotonic_us(),
            us => us,
        };
        self.publish(texture, &dirty, capture_us, &mut captured)?;
        Ok(captured)
    }

    fn publish(
        self,
        texture: &ID3D11Texture2D,
        dirty: &[Rect],
        capture_us: u64,
        captured: &mut Captured,
    ) -> Result<(), WindowsError> {
        self.skipped.extend_from_slice(dirty);
        let Some(target) = self.pool.vacant()? else {
            return Ok(());
        };
        self.scaler.copy(self.gpu, texture, &target)?;
        let dirty = std::mem::take(self.skipped);
        captured.frame = Some(self.pool.publish(target, capture_us, dirty.clone())?);
        captured.dirty = dirty;
        Ok(())
    }
}

fn open_source(
    gpu: &Gpu,
    output: &DisplayOutput,
    visibility: &CaptureVisibility,
) -> Result<Source, WindowsError> {
    let mut attempts = 0;
    loop {
        match Duplication::open(gpu, &output.output) {
            Ok(duplication) => {
                visibility.set_blind_to_secure_desktop(false);
                return Ok(Source::Duplication(duplication));
            }
            Err(WindowsError::Os { code, .. })
                if after_duplication_failed(code, attempts) == AfterDuplicationFailed::RetryDuplication =>
            {
                attempts += 1;
                thread::sleep(RETRY_PAUSE);
            }
            Err(error) => {
                if !matches!(error, WindowsError::Os { code, .. } if is_unsupported(code)) {
                    tracing::warn!(%error, "desktop duplication failed; falling back to Windows.Graphics.Capture");
                }
                let capture = GraphicsCapture::open(gpu, output.monitor())?;
                visibility.set_blind_to_secure_desktop(true);
                return Ok(Source::Graphics(capture, SystemCursor::default()));
            }
        }
    }
}

fn attach_to_input_desktop() -> Option<Desktop> {
    let desktop = Desktop::input().ok()?;
    desktop.attach_current_thread().ok()?;
    Some(desktop)
}
