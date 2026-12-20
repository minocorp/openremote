use std::ffi::c_void;

use openremote_proto::{Message, ui};

pub type OnMessage = extern "C" fn(ctx: *mut c_void, bytes: *const u8, len: usize);

pub(crate) struct Listener {
    on_message: OnMessage,
    ctx: *mut c_void,
}

unsafe impl Send for Listener {}

unsafe impl Sync for Listener {}

impl Listener {
    pub(crate) fn new(on_message: OnMessage, ctx: *mut c_void) -> Self {
        Self { on_message, ctx }
    }

    pub(crate) fn deliver(&self, message: &ui::FromCore) {
        let bytes = message.encode_to_vec();
        (self.on_message)(self.ctx, bytes.as_ptr(), bytes.len());
    }
}
