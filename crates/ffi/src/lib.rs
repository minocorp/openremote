mod listener;

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::{ptr, slice};

use openremote_app::{Core, SurfaceError};
use openremote_media::{Size, Surface};
use openremote_proto::{Message, ui};

pub use listener::OnMessage;
pub use openremote_app::Platform;

use crate::listener::Listener;

unsafe extern "Rust" {
    safe fn openremote_platform() -> Platform;
}

#[macro_export]
macro_rules! export_platform {
    ($platform:path) => {
        #[unsafe(no_mangle)]
        fn openremote_platform() -> $crate::Platform {
            $platform()
        }
    };
}

#[derive(Debug)]
pub struct OpenRemote {
    core: Core,
}

#[unsafe(no_mangle)]
pub extern "C" fn openremote_new(on_message: OnMessage, ctx: *mut c_void) -> *mut OpenRemote {
    let listener = Listener::new(on_message, ctx);
    guarded(ptr::null_mut(), move || {
        Core::new(openremote_platform(), move |message| listener.deliver(&message))
            .map_or(ptr::null_mut(), |core| {
                Box::into_raw(Box::new(OpenRemote { core }))
            })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openremote_send(core: *mut OpenRemote, intent: *const u8, len: usize) {
    let (core, intent) = unsafe { (borrow(core), bytes(intent, len)) };
    guarded((), || {
        if let (Some(core), Ok(intent)) = (core, ui::Intent::decode(intent)) {
            core.send(intent);
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openremote_input(core: *mut OpenRemote, session: u64, input: *const u8, len: usize) {
    let (core, input) = unsafe { (borrow(core), bytes(input, len)) };
    guarded((), || {
        if let (Some(core), Ok(input)) = (core, ui::Input::decode(input)) {
            core.input(session, input);
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openremote_attach_surface(
    core: *mut OpenRemote,
    session: u64,
    surface: *mut c_void,
    width: u32,
    height: u32,
    scale_milli: u32,
) -> i32 {
    let core = unsafe { borrow(core) };
    guarded(SURFACE_PANICKED, || {
        let Some(core) = core else {
            return SURFACE_NO_CORE;
        };
        let surface = Surface {
            handle: surface as usize,
            size: Size::new(width, height),
            scale_milli,
        };
        core.attach_surface(session, surface)
            .map_or_else(|error| surface_status(&error), |()| SURFACE_ATTACHED)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openremote_resize_surface(
    core: *mut OpenRemote,
    session: u64,
    width: u32,
    height: u32,
    scale_milli: u32,
) {
    let core = unsafe { borrow(core) };
    guarded((), || {
        if let Some(core) = core {
            core.resize_surface(session, Size::new(width, height), scale_milli);
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openremote_detach_surface(core: *mut OpenRemote, session: u64) {
    let core = unsafe { borrow(core) };
    guarded((), || {
        if let Some(core) = core {
            core.detach_surface(session);
        }
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openremote_free(core: *mut OpenRemote) {
    if core.is_null() {
        return;
    }
    let owned = unsafe { Box::from_raw(core) };
    guarded((), move || drop(owned));
}

const SURFACE_ATTACHED: i32 = 0;
const SURFACE_NO_CORE: i32 = 1;
const SURFACE_UNKNOWN_SESSION: i32 = 2;
const SURFACE_PRESENTER_FAILED: i32 = 3;
const SURFACE_SESSION_CLOSED: i32 = 4;
const SURFACE_PANICKED: i32 = 5;

fn surface_status(error: &SurfaceError) -> i32 {
    match error {
        SurfaceError::UnknownSession => SURFACE_UNKNOWN_SESSION,
        SurfaceError::Presenter(_) => SURFACE_PRESENTER_FAILED,
        SurfaceError::Closed => SURFACE_SESSION_CLOSED,
        SurfaceError::Panicked => SURFACE_PANICKED,
    }
}

fn guarded<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

unsafe fn borrow<'a>(core: *mut OpenRemote) -> Option<&'a Core> {
    unsafe { core.as_ref() }.map(|handle| &handle.core)
}

unsafe fn bytes<'a>(data: *const u8, len: usize) -> &'a [u8] {
    if data.is_null() || len == 0 {
        &[]
    } else {
        unsafe { slice::from_raw_parts(data, len) }
    }
}
