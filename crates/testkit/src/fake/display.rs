use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use bytes::Bytes;
use openremote_media::{
    Arrangement, CallError, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink, Point, Size,
};
use parking_lot::Mutex;

const FIRST_VIRTUAL_ID: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DisplayOp {
    SetMode,
    CreateVirtual,
    ResizeVirtual,
    Restore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayCall {
    Watch,
    SetMode { id: u32, mode: DisplayMode },
    CreateVirtual(DisplayMode),
    ResizeVirtual { id: u32, mode: DisplayMode },
    DestroyVirtual(u32),
    Snapshot,
    Restore(Arrangement),
}

#[derive(Clone, Default)]
pub struct FakeDisplays {
    shared: Arc<Mutex<Shared>>,
}

struct Shared {
    displays: Vec<DisplayInfo>,
    calls: Vec<DisplayCall>,
    sink: Option<Arc<dyn DisplaySink>>,
    failures: BTreeMap<DisplayOp, CallError>,
    snapshots: Vec<Vec<DisplayInfo>>,
    next_virtual_id: u32,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            displays: vec![built_in_display()],
            calls: Vec::new(),
            sink: None,
            failures: BTreeMap::new(),
            snapshots: Vec::new(),
            next_virtual_id: FIRST_VIRTUAL_ID,
        }
    }
}

impl FakeDisplays {
    pub fn calls(&self) -> Vec<DisplayCall> {
        self.shared.lock().calls.clone()
    }

    pub fn set_displays(&self, displays: Vec<DisplayInfo>) {
        self.shared.lock().displays = displays;
        self.announce();
    }

    pub fn announce(&self) {
        let (sink, displays) = {
            let shared = self.shared.lock();
            (shared.sink.clone(), shared.displays.clone())
        };
        if let Some(sink) = sink {
            sink.changed(displays);
        }
    }

    pub fn fail(&self, op: DisplayOp, error: Option<CallError>) {
        let mut shared = self.shared.lock();
        match error {
            Some(error) => shared.failures.insert(op, error),
            None => shared.failures.remove(&op),
        };
    }
}

impl fmt::Debug for FakeDisplays {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeDisplays")
            .field("displays", &self.shared.lock().displays)
            .finish_non_exhaustive()
    }
}

impl DisplayBackend for FakeDisplays {
    fn displays(&self) -> Vec<DisplayInfo> {
        self.shared.lock().displays.clone()
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        let mut shared = self.shared.lock();
        shared.calls.push(DisplayCall::Watch);
        shared.sink = Some(Arc::from(sink));
    }

    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(DisplayCall::SetMode { id, mode });
        shared.check(DisplayOp::SetMode)?;
        apply(shared.find(id, |_| true)?, mode);
        Ok(())
    }

    fn create_virtual(&mut self, mode: DisplayMode) -> Result<u32, CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(DisplayCall::CreateVirtual(mode));
        shared.check(DisplayOp::CreateVirtual)?;
        Ok(shared.add_virtual(mode))
    }

    fn resize_virtual(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(DisplayCall::ResizeVirtual { id, mode });
        shared.check(DisplayOp::ResizeVirtual)?;
        apply(shared.find(id, |display| display.is_virtual)?, mode);
        Ok(())
    }

    fn destroy_virtual(&mut self, id: u32) {
        let mut shared = self.shared.lock();
        shared.calls.push(DisplayCall::DestroyVirtual(id));
        shared
            .displays
            .retain(|display| !(display.is_virtual && display.id == id));
    }

    fn snapshot(&self) -> Arrangement {
        let mut shared = self.shared.lock();
        shared.calls.push(DisplayCall::Snapshot);
        let index = shared.snapshots.len() as u64;
        let current = shared.displays.clone();
        shared.snapshots.push(current);
        Arrangement(Bytes::copy_from_slice(&index.to_be_bytes()))
    }

    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(DisplayCall::Restore(arrangement.clone()));
        shared.check(DisplayOp::Restore)?;
        let saved = <[u8; 8]>::try_from(arrangement.0.as_ref())
            .ok()
            .and_then(|index| usize::try_from(u64::from_be_bytes(index)).ok())
            .and_then(|index| shared.snapshots.get(index).cloned())
            .ok_or(CallError::NotFound)?;
        shared.displays = saved;
        Ok(())
    }
}

impl Shared {
    fn check(&self, op: DisplayOp) -> Result<(), CallError> {
        self.failures.get(&op).cloned().map_or(Ok(()), Err)
    }

    fn find(
        &mut self,
        id: u32,
        eligible: impl Fn(&DisplayInfo) -> bool,
    ) -> Result<&mut DisplayInfo, CallError> {
        self.displays
            .iter_mut()
            .find(|display| display.id == id && eligible(display))
            .ok_or(CallError::NotFound)
    }

    fn add_virtual(&mut self, mode: DisplayMode) -> u32 {
        let id = self.next_virtual_id;
        self.next_virtual_id += 1;
        let right_edge = self
            .displays
            .iter()
            .map(|display| display.origin.x.saturating_add_unsigned(display.logical_size.w))
            .max()
            .unwrap_or(0);
        self.displays.push(DisplayInfo {
            id,
            name: "Virtual Display".to_owned(),
            pixel_size: mode.pixel_size,
            logical_size: logical_size(mode),
            scale_milli: mode.scale_milli,
            refresh_millihz: mode.refresh_millihz,
            origin: Point { x: right_edge, y: 0 },
            is_primary: false,
            is_virtual: true,
        });
        id
    }
}

fn apply(display: &mut DisplayInfo, mode: DisplayMode) {
    display.pixel_size = mode.pixel_size;
    display.logical_size = logical_size(mode);
    display.scale_milli = mode.scale_milli;
    display.refresh_millihz = mode.refresh_millihz;
}

fn logical_size(mode: DisplayMode) -> Size {
    let scale = mode.scale_milli.max(1);
    Size::new(
        mode.pixel_size.w.saturating_mul(1_000) / scale,
        mode.pixel_size.h.saturating_mul(1_000) / scale,
    )
}

fn built_in_display() -> DisplayInfo {
    DisplayInfo {
        id: 1,
        name: "Built-in Display".to_owned(),
        pixel_size: Size::new(2_560, 1_600),
        logical_size: Size::new(1_280, 800),
        scale_milli: 2_000,
        refresh_millihz: 60_000,
        origin: Point::default(),
        is_primary: true,
        is_virtual: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::witness::{Seen, Witness};

    const WINDOW: DisplayMode = DisplayMode {
        pixel_size: Size::new(1_800, 1_200),
        scale_milli: 2_000,
        refresh_millihz: 60_000,
    };

    #[test]
    fn starts_with_one_primary_built_in_display() {
        let displays = FakeDisplays::default().displays();
        assert_eq!(displays.len(), 1);
        assert!(displays[0].is_primary && !displays[0].is_virtual);
    }

    #[test]
    fn a_scripted_display_change_reaches_the_watcher() {
        let mut fake = FakeDisplays::default();
        let witness = Witness::default();
        fake.watch(witness.boxed());
        let external = DisplayInfo {
            id: 2,
            name: "External".to_owned(),
            is_primary: false,
            ..built_in_display()
        };
        let both = vec![built_in_display(), external];
        fake.set_displays(both.clone());
        assert_eq!(witness.take(), vec![Seen::Displays(both.clone())]);
        assert_eq!(fake.displays(), both);
    }

    #[test]
    fn a_virtual_display_is_placed_right_of_the_others_until_destroyed() {
        let mut fake = FakeDisplays::default();
        let id = fake.create_virtual(WINDOW).unwrap();
        let created = fake
            .displays()
            .into_iter()
            .find(|display| display.id == id)
            .unwrap();
        assert_eq!(
            (created.is_virtual, created.origin, created.logical_size),
            (true, Point { x: 1_280, y: 0 }, Size::new(900, 600))
        );
        fake.resize_virtual(
            id,
            DisplayMode {
                pixel_size: Size::new(1_000, 1_000),
                ..WINDOW
            },
        )
        .unwrap();
        assert_eq!(fake.displays()[1].pixel_size, Size::new(1_000, 1_000));
        fake.destroy_virtual(id);
        assert_eq!(fake.displays(), vec![built_in_display()]);
    }

    #[test]
    fn changing_the_mode_of_an_unknown_display_is_not_found() {
        let mut fake = FakeDisplays::default();
        assert_eq!(fake.set_mode(9, WINDOW), Err(CallError::NotFound));
        assert_eq!(fake.resize_virtual(1, WINDOW), Err(CallError::NotFound));
        fake.set_mode(1, WINDOW).unwrap();
        assert_eq!(fake.displays()[0].logical_size, Size::new(900, 600));
    }

    #[test]
    fn restoring_a_snapshot_brings_back_the_saved_arrangement() {
        let mut fake = FakeDisplays::default();
        let saved = fake.snapshot();
        fake.set_mode(1, WINDOW).unwrap();
        fake.create_virtual(WINDOW).unwrap();
        fake.restore(&saved).unwrap();
        assert_eq!(fake.displays(), vec![built_in_display()]);
        assert_eq!(
            fake.restore(&Arrangement(Bytes::from_static(b"junk"))),
            Err(CallError::NotFound)
        );
    }

    #[test]
    fn a_scripted_failure_fails_only_its_operation_until_cleared() {
        let mut fake = FakeDisplays::default();
        fake.fail(DisplayOp::CreateVirtual, Some(CallError::Unsupported));
        assert_eq!(fake.create_virtual(WINDOW), Err(CallError::Unsupported));
        assert_eq!(fake.set_mode(1, WINDOW), Ok(()));
        fake.fail(DisplayOp::CreateVirtual, None);
        assert_eq!(fake.create_virtual(WINDOW), Ok(FIRST_VIRTUAL_ID));
    }

    #[test]
    fn every_call_is_recorded_in_order() {
        let mut fake = FakeDisplays::default();
        fake.watch(Witness::default().boxed());
        let saved = fake.snapshot();
        let id = fake.create_virtual(WINDOW).unwrap();
        fake.destroy_virtual(id);
        fake.restore(&saved).unwrap();
        assert_eq!(
            fake.calls(),
            vec![
                DisplayCall::Watch,
                DisplayCall::Snapshot,
                DisplayCall::CreateVirtual(WINDOW),
                DisplayCall::DestroyVirtual(id),
                DisplayCall::Restore(saved),
            ]
        );
    }
}
