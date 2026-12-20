mod actor;
mod clipboard;
mod compositor;
mod input;
mod input_plan;
mod keyboard;
#[cfg(test)]
mod live_tests;
mod output_config;
mod outputs;

use openremote_media::{ClipboardBackend, DisplayBackend, InputBackend};
use wayland_client::Connection;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Dispatch, Proxy, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;

pub(crate) use outputs::WaylandOutputs;

use crate::error::LinuxError;

pub(crate) struct WlrootsBackends {
    pub(crate) input: Box<dyn InputBackend>,
    pub(crate) displays: Box<dyn DisplayBackend>,
    pub(crate) clipboard: Box<dyn ClipboardBackend>,
}

pub(crate) fn open() -> Result<WlrootsBackends, LinuxError> {
    let displays = outputs::WlrootsDisplays::open()?;
    let input = input::WlrootsInput::open(displays.shared())?;
    let clipboard = clipboard::WlrootsClipboard::open()?;
    Ok(WlrootsBackends {
        input: Box::new(input),
        displays: Box::new(displays),
        clipboard: Box::new(clipboard),
    })
}

pub(crate) fn virtual_input_available() -> bool {
    let Ok(connection) = connect() else {
        return false;
    };
    let Ok((globals, _queue)) = registry_queue_init::<Probe>(&connection) else {
        return false;
    };
    globals
        .contents()
        .with_list(|list| offers_virtual_input(list.iter().map(|global| global.interface.as_str())))
}

fn offers_virtual_input<'a>(interfaces: impl IntoIterator<Item = &'a str>) -> bool {
    let mut pointer = false;
    let mut keyboard = false;
    for interface in interfaces {
        pointer |= interface == ZwlrVirtualPointerManagerV1::interface().name;
        keyboard |= interface == ZwpVirtualKeyboardManagerV1::interface().name;
    }
    pointer && keyboard
}

pub(super) fn connect() -> Result<Connection, LinuxError> {
    Connection::connect_to_env().map_err(|_| LinuxError::Unavailable("a wayland compositor"))
}

struct Probe;

impl Dispatch<WlRegistry, GlobalListContents> for Probe {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_input_needs_both_the_pointer_and_the_keyboard_manager() {
        let both = [
            "wl_seat",
            "zwlr_virtual_pointer_manager_v1",
            "zwp_virtual_keyboard_manager_v1",
        ];
        assert!(offers_virtual_input(both));
        assert!(!offers_virtual_input(["zwlr_virtual_pointer_manager_v1"]));
        assert!(!offers_virtual_input([
            "zwp_virtual_keyboard_manager_v1",
            "wl_output"
        ]));
        assert!(!offers_virtual_input([]));
    }
}
