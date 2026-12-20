use std::{
    thread,
    time::{Duration, Instant},
};

use bytes::Bytes;
use openremote_media::{Arrangement, CallError, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink};
use windows::Win32::Devices::Display::QDC_ONLY_ACTIVE_PATHS;

use super::{
    active, config,
    mode_choice::{self, Mode},
    modes, pipe, snapshot, vdd, watch,
};
use crate::{
    display_id::gdi_device_name,
    error::WindowsError,
    win::{wide::wide, window::WindowThread},
};

const DRIVER_TIMEOUT: Duration = Duration::from_secs(45);
const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug)]
pub struct WindowsDisplayBackend {
    watcher: Option<WindowThread>,
    last_reload: Option<Instant>,
}

impl WindowsDisplayBackend {
    pub fn new() -> Result<Self, WindowsError> {
        config::query(QDC_ONLY_ACTIVE_PATHS)?;
        Ok(Self {
            watcher: None,
            last_reload: None,
        })
    }

    fn set_driver_display_count(&mut self, count: u32) -> Result<(), WindowsError> {
        thread::sleep(vdd::wait_before_reload(self.last_reload, Instant::now()));
        let sent = pipe::send(&vdd::set_display_count(count), DRIVER_TIMEOUT);
        self.last_reload = Some(Instant::now());
        sent
    }

    fn add_virtual(&mut self) -> Result<u32, WindowsError> {
        let before = active::virtual_ids()?;
        let count = active::driver_target_count()?;
        self.set_driver_display_count(count.saturating_add(1))?;
        wait_for("a new virtual display", || {
            active::virtual_ids()
                .ok()
                .and_then(|after| vdd::appeared(&before, &after))
        })
    }

    fn remove_virtual(&mut self, id: u32) -> Result<(), WindowsError> {
        let before = active::virtual_ids()?;
        if !before.contains(&id) {
            tracing::debug!(id, "no virtual display to remove");
            return Ok(());
        }
        let count = active::driver_target_count()?;
        if count <= 1 {
            return Err(WindowsError::Unsupported(
                "removing the last Virtual-Display-Driver display",
            ));
        }
        self.set_driver_display_count(count - 1)?;
        wait_for("a virtual display to go away", || {
            active::virtual_ids()
                .ok()
                .filter(|after| after.len() < before.len())
                .map(drop)
        })
    }
}

impl DisplayBackend for WindowsDisplayBackend {
    fn displays(&self) -> Vec<DisplayInfo> {
        active::current()
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        self.watcher = None;
        match watch::spawn(sink) {
            Ok(watcher) => self.watcher = Some(watcher),
            Err(error) => tracing::warn!(%error, "could not watch for display changes"),
        }
    }

    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        apply_mode(id, mode)
    }

    fn create_virtual(&mut self, mode: DisplayMode) -> Result<u32, CallError> {
        let id = self.add_virtual()?;
        if let Err(error) = apply_mode(id, mode) {
            self.destroy_virtual(id);
            return Err(error);
        }
        Ok(id)
    }

    fn resize_virtual(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        if !active::virtual_ids()?.contains(&id) {
            return Err(CallError::NotFound);
        }
        apply_mode(id, mode)
    }

    fn destroy_virtual(&mut self, id: u32) {
        if let Err(error) = self.remove_virtual(id) {
            tracing::warn!(%error, id, "could not remove a virtual display");
        }
    }

    fn snapshot(&self) -> Arrangement {
        match snapshot::capture() {
            Ok(bytes) => Arrangement(Bytes::from(bytes)),
            Err(error) => {
                tracing::warn!(%error, "could not save the display arrangement");
                Arrangement::default()
            }
        }
    }

    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError> {
        snapshot::restore(&arrangement.0)
    }
}

fn apply_mode(id: u32, mode: DisplayMode) -> Result<(), CallError> {
    let device = wide(&gdi_device_name(id));
    let requested = Mode {
        width: mode.pixel_size.w,
        height: mode.pixel_size.h,
        refresh_millihz: mode.refresh_millihz,
    };
    let chosen = mode_choice::closest(requested, &modes::supported(&device)).ok_or(CallError::NotFound)?;
    modes::apply(&device, chosen).map_err(CallError::from)
}

fn wait_for<T>(what: &'static str, mut check: impl FnMut() -> Option<T>) -> Result<T, WindowsError> {
    let deadline = Instant::now() + DRIVER_TIMEOUT;
    loop {
        if let Some(found) = check() {
            return Ok(found);
        }
        if Instant::now() >= deadline {
            return Err(WindowsError::TimedOut(what));
        }
        thread::sleep(POLL_INTERVAL);
    }
}
