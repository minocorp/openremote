use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use openremote_media::{CallError, DisplayInfo};
use reis::ei;
use reis::event::{Connection, Device, DeviceCapability, EiEvent};

use super::plan::{Emit, Motion, narrow};
use super::regions::Area;
use super::table::{Abilities, Table};
use super::typing::{Stroke, Typist};
use crate::clock::monotonic_us;
use crate::error::LinuxError;
use crate::pointer::Region;

const CLIENT_NAME: &str = "OpenRemote";
const DEVICES_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Connecting,
    Open,
    Closed,
}

struct State {
    phase: Phase,
    connection: Option<Connection>,
    table: Table<Device>,
    sequence: u32,
    ever_resumed: bool,
}

pub(super) struct Link {
    state: Mutex<State>,
    changed: Condvar,
    streams: Vec<Area>,
}

#[derive(Debug, PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
}

pub(super) fn display_region(displays: &[DisplayInfo], id: u32) -> Option<Region> {
    let display = displays.iter().find(|display| display.id == id)?;
    Some(Region {
        x: display.origin.x,
        y: display.origin.y,
        w: display.logical_size.w,
        h: display.logical_size.h,
    })
}

fn areas_of(device: &Device) -> Vec<Area> {
    device
        .regions()
        .iter()
        .map(|region| Area {
            rect: Region {
                x: i32::try_from(region.x).unwrap_or(i32::MAX),
                y: i32::try_from(region.y).unwrap_or(i32::MAX),
                w: region.width,
                h: region.height,
            },
            mapping_id: region.mapping_id.clone(),
        })
        .collect()
}

fn typist_of(device: &Device) -> Option<Typist> {
    let keymap = device.keymap()?;
    let file = File::from(keymap.fd.try_clone().ok()?);
    let mut bytes = vec![0; usize::try_from(keymap.size).ok()?];
    file.read_exact_at(&mut bytes, 0).ok()?;
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    Typist::from_keymap_text(std::str::from_utf8(&bytes[..end]).ok()?)
}

fn flush(connection: Option<&Connection>) {
    if let Some(Err(error)) = connection.map(Connection::flush) {
        tracing::debug!(%error, "sending to the input server failed");
    }
}

fn frame(connection: &Connection, device: &Device) {
    device.device().frame(connection.serial(), monotonic_us());
}

impl Link {
    pub(super) fn start(streams: Vec<Area>, eis: OwnedFd) -> Result<Arc<Self>, LinuxError> {
        let context = ei::Context::new(UnixStream::from(eis))?;
        let link = Arc::new(Self {
            state: Mutex::new(State {
                phase: Phase::Connecting,
                connection: None,
                table: Table::default(),
                sequence: 0,
                ever_resumed: false,
            }),
            changed: Condvar::new(),
            streams,
        });
        let task = Arc::clone(&link);
        thread::Builder::new()
            .name("openremote-eis".into())
            .spawn(move || {
                if let Err(error) = task.drive(&context) {
                    tracing::debug!(%error, "the input connection ended");
                }
                task.close();
            })?;
        Ok(link)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close(&self) {
        self.lock().phase = Phase::Closed;
        self.changed.notify_all();
    }

    fn drive(&self, context: &ei::Context) -> Result<(), LinuxError> {
        let (connection, events) = context
            .handshake_blocking(CLIENT_NAME, ei::handshake::ContextType::Sender)
            .map_err(|error| LinuxError::failed("the input handshake", error))?;
        {
            let mut state = self.lock();
            state.connection = Some(connection);
            state.phase = Phase::Open;
        }
        for event in events {
            let event = event.map_err(|error| LinuxError::failed("reading input events", error))?;
            if self.apply(event) == Flow::Stop {
                break;
            }
            self.changed.notify_all();
        }
        Ok(())
    }

    fn apply(&self, event: EiEvent) -> Flow {
        let mut state = self.lock();
        match event {
            EiEvent::SeatAdded(added) => {
                added.seat.bind_capabilities(
                    DeviceCapability::PointerAbsolute
                        | DeviceCapability::Button
                        | DeviceCapability::Scroll
                        | DeviceCapability::Keyboard,
                );
                flush(state.connection.as_ref());
            }
            EiEvent::DeviceAdded(added) => {
                let device = added.device;
                let abilities = Abilities {
                    absolute: device.has_capability(DeviceCapability::PointerAbsolute),
                    button: device.has_capability(DeviceCapability::Button),
                    scroll: device.has_capability(DeviceCapability::Scroll),
                    keyboard: device.has_capability(DeviceCapability::Keyboard),
                };
                let typist = typist_of(&device).filter(|_| abilities.keyboard);
                state
                    .table
                    .add(device.clone(), abilities, areas_of(&device), typist);
            }
            EiEvent::DeviceResumed(resumed) => {
                state.table.set_resumed(&resumed.device, true);
                state.ever_resumed = true;
                let sequence = state.sequence;
                state.sequence = sequence.wrapping_add(1);
                if let Some(connection) = &state.connection {
                    resumed
                        .device
                        .device()
                        .start_emulating(connection.serial(), sequence);
                }
                flush(state.connection.as_ref());
            }
            EiEvent::DevicePaused(paused) => state.table.set_resumed(&paused.device, false),
            EiEvent::DeviceRemoved(removed) => state.table.remove(&removed.device),
            EiEvent::Disconnected(disconnected) => {
                tracing::debug!(reason = ?disconnected.reason, "the input server disconnected");
                return Flow::Stop;
            }
            _ => {}
        }
        Flow::Continue
    }

    pub(super) fn wait_for_devices(&self) -> Result<(), CallError> {
        self.wait_until(|state| state.ever_resumed)
    }

    fn wait_until(&self, done: impl Fn(&State) -> bool) -> Result<(), CallError> {
        let (state, _) = self
            .changed
            .wait_timeout_while(self.lock(), DEVICES_WAIT, |state| {
                state.phase != Phase::Closed && !done(state)
            })
            .unwrap_or_else(PoisonError::into_inner);
        match state.phase {
            Phase::Closed => Err(CallError::Disconnected),
            _ if done(&state) => Ok(()),
            _ => Err(CallError::TimedOut),
        }
    }

    fn open(&self) -> Result<(MutexGuard<'_, State>, Connection), CallError> {
        let state = self.lock();
        match (&state.phase, state.connection.clone()) {
            (Phase::Open, Some(connection)) => Ok((state, connection)),
            _ => Err(CallError::Disconnected),
        }
    }

    pub(super) fn deliver(&self, displays: &[DisplayInfo], emits: &[Emit]) -> Result<(), CallError> {
        let (mut state, connection) = self.open()?;
        let sent = emits
            .iter()
            .try_for_each(|&emit| self.send(&mut state, &connection, displays, emit));
        let flushed = connection
            .flush()
            .map_err(|error| CallError::Failed(format!("sending input failed: {error}")));
        sent.and(flushed)
    }

    fn send(
        &self,
        state: &mut State,
        connection: &Connection,
        displays: &[DisplayInfo],
        emit: Emit,
    ) -> Result<(), CallError> {
        match emit {
            Emit::Move(at) => {
                let display = display_region(displays, at.display).ok_or(CallError::NotFound)?;
                let (device, region) = state
                    .table
                    .pointer(display, &self.streams)
                    .ok_or(CallError::NotFound)?;
                let (x, y) = region.point(at.x, at.y);
                device
                    .interface::<ei::PointerAbsolute>()
                    .ok_or(CallError::Unsupported)?
                    .motion_absolute(narrow(x), narrow(y));
                frame(connection, device);
            }
            Emit::Button { code, down } => {
                let device = state.table.button().ok_or(CallError::Unsupported)?;
                let button = device.interface::<ei::Button>().ok_or(CallError::Unsupported)?;
                button.button(
                    code,
                    if down {
                        ei::button::ButtonState::Press
                    } else {
                        ei::button::ButtonState::Released
                    },
                );
                frame(connection, device);
            }
            Emit::Scroll(motion) => {
                let device = state.table.scroll().ok_or(CallError::Unsupported)?;
                let scroll = device.interface::<ei::Scroll>().ok_or(CallError::Unsupported)?;
                match motion {
                    Motion::Discrete { x, y } => scroll.scroll_discrete(x, y),
                    Motion::Smooth { x, y } => scroll.scroll(x, y),
                }
                frame(connection, device);
            }
            Emit::ScrollStop => {
                let device = state.table.scroll().ok_or(CallError::Unsupported)?;
                let scroll = device.interface::<ei::Scroll>().ok_or(CallError::Unsupported)?;
                scroll.scroll_stop(1, 1, 0);
                frame(connection, device);
            }
            Emit::Key { code, down } => {
                let device = state.table.keyboard().ok_or(CallError::Unsupported)?;
                press(connection, device, code, down)?;
            }
        }
        Ok(())
    }

    pub(super) fn type_text(&self, text: &str) -> Result<(), CallError> {
        let (state, connection) = self.open()?;
        let (device, typist) = state.table.typing().ok_or(CallError::Unsupported)?;
        let strokes = typist.plan(text).ok_or(CallError::Unsupported)?;
        let sent = strokes
            .iter()
            .flat_map(Stroke::events)
            .try_for_each(|(code, down)| press(&connection, device, code, down));
        let flushed = connection
            .flush()
            .map_err(|error| CallError::Failed(format!("typing failed: {error}")));
        sent.and(flushed)
    }
}

fn press(connection: &Connection, device: &Device, code: u32, down: bool) -> Result<(), CallError> {
    let keyboard = device.interface::<ei::Keyboard>().ok_or(CallError::Unsupported)?;
    keyboard.key(
        code,
        if down {
            ei::keyboard::KeyState::Press
        } else {
            ei::keyboard::KeyState::Released
        },
    );
    frame(connection, device);
    Ok(())
}

#[cfg(test)]
mod tests;
