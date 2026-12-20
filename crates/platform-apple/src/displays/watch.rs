use std::{
    ffi::c_void,
    sync::{Mutex, PoisonError},
};

use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayChangeSummaryFlags, CGDisplayRegisterReconfigurationCallback,
    CGDisplayRemoveReconfigurationCallback,
};
use openremote_media::{DisplayInfo, DisplaySink};

use crate::{
    displays::query::{self, status},
    error::AppleError,
    latest::Latest,
};

pub(crate) struct DisplayWatch {
    state: *mut WatchState,
}

unsafe impl Send for DisplayWatch {}

struct WatchState {
    sink: Box<dyn DisplaySink>,
    latest: Mutex<Latest<Vec<DisplayInfo>>>,
}

impl WatchState {
    fn report(&self) {
        let fresh = self
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fresh(query::current_displays());
        if let Some(displays) = fresh {
            self.sink.changed(displays);
        }
    }
}

impl DisplayWatch {
    pub(crate) fn start(sink: Box<dyn DisplaySink>) -> Result<Self, AppleError> {
        let state = Box::new(WatchState {
            sink,
            latest: Mutex::new(Latest::default()),
        });
        state.report();
        let state = Box::into_raw(state);
        let registered =
            unsafe { CGDisplayRegisterReconfigurationCallback(Some(reconfigured), state.cast()) };
        if let Err(error) = status("CGDisplayRegisterReconfigurationCallback", registered) {
            drop(unsafe { Box::from_raw(state) });
            return Err(error);
        }
        Ok(Self { state })
    }
}

impl Drop for DisplayWatch {
    fn drop(&mut self) {
        unsafe { CGDisplayRemoveReconfigurationCallback(Some(reconfigured), self.state.cast()) };
        drop(unsafe { Box::from_raw(self.state) });
    }
}

unsafe extern "C-unwind" fn reconfigured(
    _display: CGDirectDisplayID,
    flags: CGDisplayChangeSummaryFlags,
    state: *mut c_void,
) {
    if flags.contains(CGDisplayChangeSummaryFlags::BeginConfigurationFlag) {
        return;
    }
    if let Some(state) = unsafe { state.cast::<WatchState>().as_ref() } {
        state.report();
    }
}
