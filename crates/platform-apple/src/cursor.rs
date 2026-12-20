use std::{
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    thread::JoinHandle,
    time::Duration,
};

use objc2::rc::Retained;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSCursor};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGDirectDisplayID, CGDisplayBounds, CGEvent};
use objc2_foundation::NSDictionary;
use openremote_media::{Bytes, CursorPosition, CursorShape, Point, StreamSink};

use crate::{
    display_ids::Screen,
    error::AppleError,
    pointer::{self, Bounds, CursorTracker},
    system,
};

const INTERVAL: Duration = Duration::from_micros(16_667);

pub(crate) struct CursorWatch {
    stop: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

struct SystemCursor {
    representation: Retained<NSBitmapImageRep>,
    hotspot: Point,
    scale_milli: u32,
    fingerprint: u64,
}

impl CursorWatch {
    pub(crate) fn start(
        display: Screen,
        backing_scale: f64,
        sink: Arc<dyn StreamSink>,
    ) -> Result<Self, AppleError> {
        let (stop, stopped) = mpsc::channel();
        let thread = system::spawn_interactive("openremote-cursor", move || {
            watch(display, backing_scale, &*sink, &stopped);
        })
        .map_err(|_| AppleError::Unavailable("cursor thread"))?;
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for CursorWatch {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn watch(display: Screen, backing_scale: f64, sink: &dyn StreamSink, stopped: &mpsc::Receiver<()>) {
    let mut tracker = CursorTracker::default();
    loop {
        if let Some(cursor) = read_cursor(backing_scale)
            && tracker.shape_changed(cursor.fingerprint)
            && let Some(shape) = cursor.shape()
        {
            sink.cursor_shape(shape);
        }
        let position = current_position(display);
        if tracker.moved(position) {
            sink.cursor_position(position);
        }
        if !matches!(stopped.recv_timeout(INTERVAL), Err(RecvTimeoutError::Timeout)) {
            return;
        }
    }
}

pub(crate) fn current_position(display: Screen) -> CursorPosition {
    let location = global_location();
    pointer::position(
        display.wire,
        location.x,
        location.y,
        display_bounds(display.native),
    )
}

pub(crate) fn global_location() -> CGPoint {
    CGEvent::new(None).map_or_default(|event| CGEvent::location(Some(&event)))
}

pub(crate) fn display_bounds(display: CGDirectDisplayID) -> Bounds {
    let bounds = CGDisplayBounds(display);
    Bounds {
        x: bounds.origin.x,
        y: bounds.origin.y,
        w: bounds.size.width,
        h: bounds.size.height,
    }
}

fn read_cursor(backing_scale: f64) -> Option<SystemCursor> {
    let cursor = current_system_cursor()?;
    let image = cursor.image();
    let points = image.size();
    let representations: Vec<Retained<NSBitmapImageRep>> = image
        .representations()
        .iter()
        .filter_map(|representation| representation.downcast::<NSBitmapImageRep>().ok())
        .collect();
    let widths: Vec<usize> = representations
        .iter()
        .map(|rep| usize::try_from(rep.pixelsWide()).unwrap_or(0))
        .collect();
    let chosen = pointer::pick_representation(&widths, points.width * backing_scale)?;
    let representation = representations.into_iter().nth(chosen)?;
    let scale = pixel_scale(widths[chosen], points.width)?;
    let hot = cursor.hotSpot();
    let hotspot = Point {
        x: scaled_coordinate(hot.x, scale),
        y: scaled_coordinate(hot.y, scale),
    };
    let fingerprint = pointer::fingerprint(
        (hotspot.x, hotspot.y),
        widths[chosen],
        bitmap_bytes(&representation),
    );
    let scale_milli = scaled_coordinate(1000.0, scale).unsigned_abs();
    Some(SystemCursor {
        representation,
        hotspot,
        scale_milli,
        fingerprint,
    })
}

impl SystemCursor {
    fn shape(&self) -> Option<CursorShape> {
        let png = png_data(&self.representation)?;
        Some(CursorShape {
            id: pointer::shape_id(&png),
            png: Bytes::from(png),
            hotspot: self.hotspot,
            scale_milli: self.scale_milli,
        })
    }
}

fn pixel_scale(pixels_wide: usize, points_wide: f64) -> Option<f64> {
    let pixels = f64::from(u32::try_from(pixels_wide).ok()?);
    (points_wide > 0.0).then(|| pixels / points_wide)
}

#[allow(clippy::cast_possible_truncation)]
fn scaled_coordinate(value: f64, scale: f64) -> i32 {
    let scaled = (value * scale).round();
    if scaled.is_finite() {
        scaled.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        0
    }
}

#[allow(deprecated)]
fn current_system_cursor() -> Option<Retained<NSCursor>> {
    NSCursor::currentSystemCursor()
}

fn png_data(representation: &NSBitmapImageRep) -> Option<Vec<u8>> {
    let properties = NSDictionary::new();
    let data = unsafe {
        representation.representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)
    }?;
    Some(data.to_vec())
}

fn bitmap_bytes(representation: &NSBitmapImageRep) -> &[u8] {
    let planes = if representation.isPlanar() {
        representation.samplesPerPixel()
    } else {
        1
    };
    let length = representation.bytesPerPlane().saturating_mul(planes);
    let data = representation.bitmapData();
    match usize::try_from(length) {
        Ok(length) if !data.is_null() && length > 0 => bitmap_slice_owned_by_representation(data, length),
        _ => &[],
    }
}

fn bitmap_slice_owned_by_representation<'a>(data: *mut u8, length: usize) -> &'a [u8] {
    unsafe { std::slice::from_raw_parts(data, length) }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::fixture::{RecordingSink, SinkEvent, decode_png};

    #[test]
    fn the_system_cursor_reads_as_a_png_with_its_hotspot_inside() {
        let cursor = read_cursor(2.0).unwrap();
        let shape = cursor.shape().unwrap();
        let (size, _) = decode_png(&shape.png);
        assert!(size.w > 0 && size.h > 0);
        assert!(
            (0..i32::try_from(size.w).unwrap()).contains(&shape.hotspot.x)
                && (0..i32::try_from(size.h).unwrap()).contains(&shape.hotspot.y)
        );
        assert!(shape.scale_milli >= 1000);
        assert_eq!(shape.id, pointer::shape_id(&shape.png));
    }

    #[test]
    fn an_unchanged_cursor_keeps_its_fingerprint() {
        assert_eq!(
            read_cursor(2.0).unwrap().fingerprint,
            read_cursor(2.0).unwrap().fingerprint
        );
    }

    #[test]
    fn watching_reports_the_shape_and_the_position_without_waiting_for_a_change() {
        let (sender, events) = mpsc::channel();
        let display = Screen::from_wire(0).unwrap();
        let watch = CursorWatch::start(display, 2.0, Arc::new(RecordingSink(sender))).unwrap();
        let first = events.recv_timeout(Duration::from_secs(2)).unwrap();
        let second = events.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(watch);
        assert!(matches!(first, SinkEvent::Shape(shape) if !shape.png.is_empty()));
        assert!(matches!(second, SinkEvent::Position(position) if position.display == display.wire));
    }
}
