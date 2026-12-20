use std::time::{Duration, Instant};

use openremote_media::{CallError, ClipboardData, ClipboardFormat};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{Atom, ConnectionExt as _, EventMask, Property},
    },
};

use super::{
    atoms::Atoms,
    targets::{self, Target},
};
use crate::{error::LinuxError, x11::connection::Session};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CLIPBOARD_BYTES: usize = 256 * 1024 * 1024;
const WHOLE_PROPERTY: u32 = u32::MAX / 4;

fn failed(error: impl std::fmt::Display) -> CallError {
    CallError::Failed(error.to_string())
}

fn atoms_in(bytes: &[u8]) -> Vec<Atom> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|atom| Atom::from_ne_bytes(*atom))
        .collect()
}

pub(super) struct Requestor {
    session: Session,
    atoms: Atoms,
}

impl Requestor {
    pub(super) fn new() -> Result<Self, LinuxError> {
        let session = Session::open(EventMask::PROPERTY_CHANGE)?;
        let atoms = Atoms::new(&session.conn)
            .map_err(crate::x11::connection::failed("interning clipboard atoms"))?
            .reply()
            .map_err(crate::x11::connection::failed("interning clipboard atoms"))?;
        Ok(Self { session, atoms })
    }

    pub(super) fn atoms(&self) -> Atoms {
        self.atoms
    }

    pub(super) fn targets(&self) -> Result<Vec<Target>, CallError> {
        let bytes = self.fetch(self.atoms.TARGETS)?;
        Ok(atoms_in(&bytes)
            .into_iter()
            .filter_map(|atom| self.atoms.target(atom))
            .collect())
    }

    pub(super) fn read(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        let target = targets::best_target(format, &self.targets()?).ok_or(CallError::NotFound)?;
        let bytes = self.fetch(self.atoms.atom(target))?;
        targets::decode(target, bytes).ok_or(CallError::NotFound)
    }

    fn fetch(&self, target: Atom) -> Result<Vec<u8>, CallError> {
        let conn = &self.session.conn;
        let (window, property) = (self.session.window, self.atoms.OPENREMOTE_CLIPBOARD);
        conn.delete_property(window, property).map_err(failed)?;
        conn.convert_selection(
            window,
            self.atoms.CLIPBOARD,
            target,
            property,
            x11rb::CURRENT_TIME,
        )
        .map_err(failed)?;
        conn.flush().map_err(failed)?;
        loop {
            if let Event::SelectionNotify(notify) = self.next_event()?
                && notify.requestor == window
                && notify.target == target
            {
                if notify.property == x11rb::NONE {
                    return Err(CallError::NotFound);
                }
                break;
            }
        }
        let (kind, first) = self.take_property()?;
        if kind != self.atoms.INCR {
            return Ok(first);
        }
        let mut data = Vec::new();
        loop {
            if let Event::PropertyNotify(notify) = self.next_event()?
                && notify.window == window
                && notify.atom == property
                && notify.state == Property::NEW_VALUE
            {
                let (_, chunk) = self.take_property()?;
                if chunk.is_empty() {
                    return Ok(data);
                }
                if data.len() + chunk.len() > MAX_CLIPBOARD_BYTES {
                    return Err(CallError::Failed("the clipboard content is too large".to_owned()));
                }
                data.extend(chunk);
            }
        }
    }

    fn take_property(&self) -> Result<(Atom, Vec<u8>), CallError> {
        let reply = self
            .session
            .conn
            .get_property(
                true,
                self.session.window,
                self.atoms.OPENREMOTE_CLIPBOARD,
                x11rb::protocol::xproto::AtomEnum::ANY,
                0,
                WHOLE_PROPERTY,
            )
            .map_err(failed)?
            .reply()
            .map_err(failed)?;
        Ok((reply.type_, reply.value))
    }

    fn next_event(&self) -> Result<Event, CallError> {
        let conn = &self.session.conn;
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        loop {
            if let Some(event) = conn.poll_for_event().map_err(failed)? {
                return Ok(event);
            }
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or(CallError::TimedOut)?;
            let timeout = Timespec::try_from(remaining).map_err(failed)?;
            let mut fds = [PollFd::new(conn.stream(), PollFlags::IN)];
            match poll(&mut fds, Some(&timeout)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(failed(error)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_targets_property_is_a_list_of_native_endian_atoms() {
        let bytes: Vec<u8> = [7u32, 300].iter().flat_map(|atom| atom.to_ne_bytes()).collect();
        assert_eq!(atoms_in(&bytes), [7, 300]);
        assert_eq!(atoms_in(&[1, 2, 3]), Vec::<Atom>::new());
    }
}
