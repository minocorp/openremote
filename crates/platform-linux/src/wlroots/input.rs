use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;

use openremote_media::{CallError, HostInput, InputBackend, InputPolicy, MouseButton, PointerAt};
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_keyboard::{self, KeymapFormat, WlKeyboard};
use wayland_client::protocol::wl_pointer::{Axis as WlAxis, AxisSource, ButtonState};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use super::actor::Actor;
use super::input_plan::{Axis, ScrollStep, Source, absolute, scroll_steps, wayland_millis};
use super::keyboard::{Keyboard, Modifiers, plan_typing, temporary_keymap};
use super::outputs::SharedDisplays;
use crate::clock::monotonic_us;
use crate::error::LinuxError;
use crate::keys::{HeldKeys, evdev_button, evdev_key, os_repeat_policy};

const KEY_RELEASED: u32 = 0;
const KEY_PRESSED: u32 = 1;

fn now() -> u32 {
    wayland_millis(monotonic_us())
}

fn keymap_text(mut bytes: Vec<u8>) -> Option<String> {
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    bytes.truncate(end);
    String::from_utf8(bytes).ok()
}

fn upload_keymap(keyboard: &ZwpVirtualKeyboardV1, text: &str) -> Result<(), LinuxError> {
    let mut file =
        File::from(memfd_create("openremote-keymap", MemfdFlags::CLOEXEC).map_err(std::io::Error::from)?);
    file.write_all(text.as_bytes())?;
    file.write_all(&[0])?;
    let size = u32::try_from(text.len() + 1)
        .map_err(|_| LinuxError::failed("uploading a keymap", "it is too large"))?;
    keyboard.keymap(KeymapFormat::XkbV1.into(), file.as_fd(), size);
    Ok(())
}

#[derive(Default)]
struct SeatProbe {
    has_keyboard: bool,
    keymap: Option<String>,
}

impl Dispatch<WlRegistry, GlobalListContents> for SeatProbe {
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

impl Dispatch<WlSeat, ()> for SeatProbe {
    fn event(
        state: &mut Self,
        _: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            state.has_keyboard = capabilities
                .into_result()
                .is_ok_and(|capabilities| capabilities.contains(Capability::Keyboard));
        }
    }
}

impl Dispatch<WlKeyboard, ()> for SeatProbe {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap { format, fd, size } = event
            && matches!(format.into_result(), Ok(KeymapFormat::XkbV1))
            && state.keymap.is_none()
        {
            state.keymap = read_keymap(fd, size);
        }
    }
}

fn read_keymap(fd: OwnedFd, size: u32) -> Option<String> {
    let mut bytes = vec![0; usize::try_from(size).ok()?];
    File::from(fd).read_exact_at(&mut bytes, 0).ok()?;
    keymap_text(bytes)
}

fn read_seat_keymap(connection: &Connection) -> Option<String> {
    let (globals, mut queue) = registry_queue_init::<SeatProbe>(connection).ok()?;
    let handle = queue.handle();
    let seat: WlSeat = globals.bind(&handle, 1..=7, ()).ok()?;
    let mut probe = SeatProbe::default();
    queue.roundtrip(&mut probe).ok()?;
    if !probe.has_keyboard {
        return None;
    }
    let keyboard = seat.get_keyboard(&handle, ());
    queue.roundtrip(&mut probe).ok()?;
    if keyboard.version() >= 3 {
        keyboard.release();
    }
    probe.keymap
}

pub(crate) struct InputState {
    pointer: ZwlrVirtualPointerV1,
    keyboard: ZwpVirtualKeyboardV1,
    displays: SharedDisplays,
    typing: Keyboard,
    held: HeldKeys,
}

impl Dispatch<WlRegistry, GlobalListContents> for InputState {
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

delegate_noop!(InputState: ignore WlSeat);
delegate_noop!(InputState: ZwlrVirtualPointerManagerV1);
delegate_noop!(InputState: ZwlrVirtualPointerV1);
delegate_noop!(InputState: ZwpVirtualKeyboardManagerV1);
delegate_noop!(InputState: ZwpVirtualKeyboardV1);

fn setup(
    connection: &Connection,
    displays: SharedDisplays,
) -> Result<(wayland_client::EventQueue<InputState>, InputState), LinuxError> {
    let seat_keymap = read_seat_keymap(connection);
    let (globals, mut queue) = registry_queue_init::<InputState>(connection)
        .map_err(|error| LinuxError::failed("the wayland registry", error))?;
    let handle = queue.handle();
    let seat: WlSeat = globals
        .bind(&handle, 1..=1, ())
        .map_err(|_| LinuxError::Unavailable("a wayland seat"))?;
    let pointers: ZwlrVirtualPointerManagerV1 = globals
        .bind(&handle, 1..=2, ())
        .map_err(|_| LinuxError::Unavailable("the virtual pointer protocol"))?;
    let keyboards: ZwpVirtualKeyboardManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|_| LinuxError::Unavailable("the virtual keyboard protocol"))?;
    let typing = Keyboard::new(seat_keymap)?;
    let keyboard = keyboards.create_virtual_keyboard(&seat, &handle, ());
    upload_keymap(&keyboard, typing.keymap_text())?;
    let mut state = InputState {
        pointer: pointers.create_virtual_pointer(Some(&seat), &handle, ()),
        keyboard,
        displays,
        typing,
        held: HeldKeys::default(),
    };
    queue
        .roundtrip(&mut state)
        .map_err(|error| LinuxError::failed("starting virtual input", error))?;
    Ok((queue, state))
}

impl InputState {
    fn send_modifiers(&self, modifiers: Modifiers) {
        self.keyboard.modifiers(
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            modifiers.group,
        );
    }

    fn key(&mut self, evdev: u32, down: bool) {
        self.keyboard
            .key(now(), evdev, if down { KEY_PRESSED } else { KEY_RELEASED });
        if let Some(modifiers) = self.typing.press(evdev, down) {
            self.send_modifiers(modifiers);
        }
    }

    fn move_to(&self, at: PointerAt) -> Result<(), CallError> {
        let target = {
            let displays = self
                .displays
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            absolute(&displays, at)
        }
        .ok_or(CallError::NotFound)?;
        self.pointer
            .motion_absolute(now(), target.x, target.y, target.x_extent, target.y_extent);
        self.pointer.frame();
        Ok(())
    }

    fn press_button(&self, button: MouseButton, down: bool) {
        let state = if down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        self.pointer.button(now(), evdev_button(button), state);
        self.pointer.frame();
    }

    fn scroll(&self, steps: &[ScrollStep]) {
        let time = now();
        for step in steps {
            match *step {
                ScrollStep::Source(source) => self.pointer.axis_source(match source {
                    Source::Wheel => AxisSource::Wheel,
                    Source::Finger => AxisSource::Finger,
                    Source::Continuous => AxisSource::Continuous,
                }),
                ScrollStep::Clicks { axis, value, clicks } => {
                    self.pointer.axis_discrete(time, wl_axis(axis), value, clicks);
                }
                ScrollStep::Smooth { axis, value } => self.pointer.axis(time, wl_axis(axis), value),
                ScrollStep::Stop(axis) => self.pointer.axis_stop(time, wl_axis(axis)),
            }
        }
        self.pointer.frame();
    }

    fn inject(&mut self, input: HostInput) -> Result<(), CallError> {
        match input {
            HostInput::Key { usage, down } => {
                self.held.key(usage, down);
                if let Some(evdev) = evdev_key(usage) {
                    self.key(evdev, down);
                } else {
                    tracing::debug!(usage, "no evdev key for this usage");
                }
                Ok(())
            }
            HostInput::Button { button, down, at } => {
                self.move_to(at)?;
                self.held.button(button, down);
                self.press_button(button, down);
                Ok(())
            }
            HostInput::Scroll {
                dx,
                dy,
                unit,
                phase,
                at,
            } => {
                self.move_to(at)?;
                self.scroll(&scroll_steps(dx, dy, unit, phase));
                Ok(())
            }
            HostInput::PointerMove(at) => self.move_to(at),
        }
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        let batches = plan_typing(text);
        if batches.is_empty() {
            return Ok(());
        }
        let typed = batches.iter().try_for_each(|batch| {
            upload_keymap(&self.keyboard, &temporary_keymap(&batch.keysyms))?;
            self.send_modifiers(Modifiers::default());
            for &evdev in &batch.strokes {
                self.keyboard.key(now(), evdev, KEY_PRESSED);
                self.keyboard.key(now(), evdev, KEY_RELEASED);
            }
            Ok::<(), LinuxError>(())
        });
        let restored = upload_keymap(&self.keyboard, self.typing.keymap_text());
        self.send_modifiers(self.typing.modifiers());
        typed?;
        Ok(restored?)
    }

    fn release_all(&mut self) {
        let (keys, buttons) = self.held.take();
        for evdev in keys.into_iter().filter_map(evdev_key) {
            self.key(evdev, false);
        }
        for button in buttons {
            self.press_button(button, false);
        }
    }
}

fn wl_axis(axis: Axis) -> WlAxis {
    match axis {
        Axis::Vertical => WlAxis::VerticalScroll,
        Axis::Horizontal => WlAxis::HorizontalScroll,
    }
}

pub(crate) struct WlrootsInput {
    actor: Actor<InputState>,
}

impl WlrootsInput {
    pub(crate) fn open(displays: SharedDisplays) -> Result<Self, LinuxError> {
        let actor = Actor::spawn("openremote-wl-input", super::connect()?, move |connection| {
            setup(connection, displays)
        })?;
        Ok(Self { actor })
    }
}

impl InputBackend for WlrootsInput {
    fn policy(&self) -> InputPolicy {
        os_repeat_policy()
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        let input = *input;
        self.actor.call(move |state, _| state.inject(input))?
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        let text = text.to_owned();
        self.actor.call(move |state, _| state.type_text(&text))?
    }

    fn release_all(&mut self) {
        if let Err(error) = self.actor.call(|state, _| state.release_all()) {
            tracing::warn!(%error, "releasing held input failed");
        }
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seat_keymap_ends_at_its_terminating_nul() {
        assert_eq!(
            keymap_text(b"xkb_keymap {}\0\0\0".to_vec()),
            Some("xkb_keymap {}".to_owned())
        );
        assert_eq!(
            keymap_text(b"xkb_keymap {}".to_vec()),
            Some("xkb_keymap {}".to_owned())
        );
        assert_eq!(keymap_text(vec![0xff, 0xfe]), None);
    }
}
