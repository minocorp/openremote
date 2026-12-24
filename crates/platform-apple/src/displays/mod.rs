mod arrangement;
mod modes;
mod query;
mod virtual_display;
mod virtual_mode;
mod watch;

use objc2_core_graphics::{
    CGConfigureDisplayMirrorOfDisplay, CGConfigureDisplayOrigin, CGConfigureDisplayWithDisplayMode,
    CGDisplayMirrorsDisplay,
};
use openremote_media::{Arrangement, CallError, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink};

use self::{
    arrangement::{Layout, SavedDisplay},
    query::status,
    virtual_display::VirtualDisplay,
    watch::DisplayWatch,
};
use crate::{display_ids, error::AppleError};

#[derive(Default)]
pub struct MacDisplays {
    virtuals: Vec<VirtualDisplay>,
    watch: Option<DisplayWatch>,
}

impl MacDisplays {
    pub fn new() -> Self {
        Self::default()
    }

    fn virtual_display(&self, id: u32) -> Option<&VirtualDisplay> {
        let native = display_ids::native_id(id)?;
        self.virtuals.iter().find(|display| display.native == native)
    }
}

impl std::fmt::Debug for MacDisplays {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MacDisplays")
            .field("virtuals", &self.virtuals.len())
            .field("watching", &self.watch.is_some())
            .finish()
    }
}

impl DisplayBackend for MacDisplays {
    fn displays(&self) -> Vec<DisplayInfo> {
        query::current_displays()
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        self.watch = None;
        self.watch = DisplayWatch::start(sink)
            .inspect_err(|error| tracing::warn!(%error, "could not watch display changes"))
            .ok();
    }

    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        let native = display_ids::native_id(id).ok_or(CallError::NotFound)?;
        let candidates = query::all_modes(native);
        let choices: Vec<_> = candidates.iter().map(|candidate| candidate.choice).collect();
        let chosen = modes::nearest(&choices, mode)
            .and_then(|index| candidates.get(index))
            .ok_or(CallError::Unsupported)?;
        Ok(query::configure(|config| {
            status("CGConfigureDisplayWithDisplayMode", unsafe {
                CGConfigureDisplayWithDisplayMode(config, native, Some(&chosen.handle), None)
            })
        })?)
    }

    fn create_virtual(&mut self, mode: DisplayMode) -> Result<u32, CallError> {
        let serial = virtual_mode::free_serial(self.virtuals.iter().map(|display| display.serial));
        let display = VirtualDisplay::create(mode, serial)?;
        let id = display_ids::wire_id(display.native).ok_or(CallError::Unsupported)?;
        let native = display.native;
        self.virtuals.push(display);
        if std::env::var_os("OPENREMOTE_SOLE").is_some() {
            std::thread::sleep(std::time::Duration::from_millis(500));
            self.set_mode(id, mode)?;
            std::thread::sleep(std::time::Duration::from_millis(300));
            query::configure(|config| {
                for other in display_ids::online_displays() {
                    if other != native {
                        status("CGConfigureDisplayMirrorOfDisplay", unsafe {
                            CGConfigureDisplayMirrorOfDisplay(config, other, native)
                        })?;
                    }
                }
                Ok(())
            })?;
        }
        Ok(id)
    }

    fn resize_virtual(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        let display = self.virtual_display(id).ok_or(CallError::NotFound)?;
        if !virtual_mode::fits(mode, display.max) {
            return Err(CallError::Unsupported);
        }
        Ok(display.apply(mode)?)
    }

    fn destroy_virtual(&mut self, id: u32) {
        let native = display_ids::native_id(id);
        self.virtuals.retain(|display| Some(display.native) != native);
    }

    fn snapshot(&self) -> Arrangement {
        let displays = display_ids::online_displays()
            .into_iter()
            .filter_map(|native| {
                let mode = query::current_mode(native)?;
                let master = CGDisplayMirrorsDisplay(native);
                Some(SavedDisplay {
                    identity: query::identity(native),
                    origin: query::origin(native),
                    mode: mode.key,
                    mirrors: (master != 0).then_some(master),
                })
            })
            .collect();
        Arrangement(Layout::new(displays).encode())
    }

    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError> {
        let layout = Layout::decode(&arrangement.0)
            .ok_or_else(|| CallError::Failed("the arrangement is not one this Mac saved".to_owned()))?;
        let online = display_ids::online_displays();
        let current: Vec<_> = online.iter().map(|&native| query::identity(native)).collect();
        let saved: Vec<_> = layout.displays.iter().map(|display| display.identity).collect();
        let pairs = arrangement::pair(&saved, &current);
        Ok(query::configure(|config| {
            for &(saved_index, current_index) in &pairs {
                let (Some(saved), Some(&native)) =
                    (layout.displays.get(saved_index), online.get(current_index))
                else {
                    continue;
                };
                restore_display(config, &layout, saved, native, (&pairs, &online))?;
            }
            Ok(())
        })?)
    }
}

fn restore_display(
    config: objc2_core_graphics::CGDisplayConfigRef,
    layout: &Layout,
    saved: &SavedDisplay,
    native: u32,
    (pairs, online): (&[(usize, usize)], &[u32]),
) -> Result<(), AppleError> {
    let master = layout.master_of(saved, pairs, online);
    status("CGConfigureDisplayMirrorOfDisplay", unsafe {
        CGConfigureDisplayMirrorOfDisplay(config, native, master)
    })?;
    if master == 0 {
        let (x, y) = saved.origin;
        status("CGConfigureDisplayOrigin", unsafe {
            CGConfigureDisplayOrigin(config, native, x, y)
        })?;
    }
    let candidates = query::all_modes(native);
    let keys: Vec<_> = candidates.iter().map(|candidate| candidate.key).collect();
    if let Some(mode) = arrangement::matching_mode(saved.mode, &keys).and_then(|index| candidates.get(index))
    {
        status("CGConfigureDisplayWithDisplayMode", unsafe {
            CGConfigureDisplayWithDisplayMode(config, native, Some(&mode.handle), None)
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, mpsc};

    use openremote_media::Size;

    use super::*;

    struct Lists(Mutex<mpsc::Sender<Vec<DisplayInfo>>>);

    impl DisplaySink for Lists {
        fn changed(&self, displays: Vec<DisplayInfo>) {
            let _ = self.0.lock().unwrap().send(displays);
        }
    }

    #[test]
    fn every_listed_display_has_a_wire_id_a_mode_and_one_primary() {
        let displays = MacDisplays::new().displays();
        assert_ne!(displays, Vec::new());
        assert_eq!(displays.iter().filter(|display| display.is_primary).count(), 1);
        for display in &displays {
            assert!((1..=65_535).contains(&display.id));
            assert_ne!(display.name, "");
            assert!(display.pixel_size.w >= display.logical_size.w && display.logical_size.w > 0);
            assert!(display.scale_milli >= 1000 && display.refresh_millihz > 0);
        }
    }

    #[test]
    fn watching_reports_the_current_displays_first() {
        let (sender, receiver) = mpsc::channel();
        let mut backend = MacDisplays::new();
        backend.watch(Box::new(Lists(Mutex::new(sender))));
        assert_eq!(receiver.try_recv().unwrap(), backend.displays());
    }

    #[test]
    fn a_snapshot_decodes_back_to_every_online_display() {
        let snapshot = MacDisplays::new().snapshot();
        let layout = Layout::decode(&snapshot.0).unwrap();
        assert_eq!(layout.displays.len(), display_ids::online_displays().len());
    }

    #[test]
    fn restoring_foreign_bytes_fails_without_touching_the_displays() {
        let foreign = Arrangement(openremote_media::Bytes::from_static(b"{}"));
        assert!(matches!(
            MacDisplays::new().restore(&foreign),
            Err(CallError::Failed(_))
        ));
    }

    #[test]
    fn unknown_displays_cannot_change_mode_or_be_resized() {
        let mode = DisplayMode {
            pixel_size: Size::new(1920, 1080),
            scale_milli: 1000,
            refresh_millihz: 60_000,
        };
        let mut backend = MacDisplays::new();
        assert_eq!(backend.set_mode(65_001, mode), Err(CallError::NotFound));
        assert_eq!(backend.resize_virtual(65_001, mode), Err(CallError::NotFound));
    }

    #[test]
    #[ignore = "adds a virtual display to this Mac's desktop"]
    fn a_virtual_display_is_created_resized_within_its_frame_buffer_and_destroyed() {
        let mode = |w, h| DisplayMode {
            pixel_size: Size::new(w, h),
            scale_milli: 2000,
            refresh_millihz: 60_000,
        };
        let mut backend = MacDisplays::new();
        let id = backend.create_virtual(mode(2560, 1600)).unwrap();
        assert!(backend.virtual_display(id).is_some());
        backend.resize_virtual(id, mode(1920, 1200)).unwrap();
        assert_eq!(
            backend.resize_virtual(id, mode(8000, 6000)),
            Err(CallError::Unsupported)
        );
        backend.destroy_virtual(id);
        assert!(backend.virtual_display(id).is_none());
    }

    #[test]
    #[ignore = "switches a real display mode and back"]
    fn the_main_display_switches_to_the_nearest_mode_and_restores() {
        let mut backend = MacDisplays::new();
        let before = backend.snapshot();
        let main = backend
            .displays()
            .into_iter()
            .find(|display| display.is_primary)
            .unwrap();
        let wanted = DisplayMode {
            pixel_size: main.pixel_size,
            scale_milli: main.scale_milli,
            refresh_millihz: main.refresh_millihz,
        };
        backend.set_mode(main.id, wanted).unwrap();
        backend.restore(&before).unwrap();
    }
}
