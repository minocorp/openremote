use std::{
    ops::ControlFlow,
    sync::{Arc, Mutex, PoisonError},
};

use openremote_media::{CallError, ClipboardData, ClipboardFormat, ClipboardProvider};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        xproto::{
            Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, PropMode, Property,
            SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::{
    atoms::Atoms,
    incr::{Outgoing, chunk_size},
    targets::{self, Target},
};
use crate::{
    error::LinuxError,
    x11::connection::{EventThread, Session, Window, failed},
};

pub(super) enum Source {
    Ready(Vec<ClipboardData>),
    Provider(Box<dyn ClipboardProvider>),
}

pub(super) struct Offer {
    pub(super) formats: Vec<ClipboardFormat>,
    pub(super) source: Source,
}

impl Offer {
    fn data(&self, format: ClipboardFormat) -> Option<ClipboardData> {
        match &self.source {
            Source::Ready(items) => items.iter().find(|item| item.format() == format).cloned(),
            Source::Provider(provider) => provider
                .provide(format)
                .inspect_err(|error| tracing::debug!(%error, "the clipboard provider had no data"))
                .ok(),
        }
    }
}

type SharedOffer = Arc<Mutex<Option<Arc<Offer>>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Wanted {
    Targets,
    Data(Target),
    Refused,
}

pub(super) fn classify(atoms: &Atoms, formats: &[ClipboardFormat], requested: Atom) -> Wanted {
    if requested == atoms.TARGETS {
        return Wanted::Targets;
    }
    match atoms.target(requested) {
        Some(target) if formats.contains(&target.format()) => Wanted::Data(target),
        _ => Wanted::Refused,
    }
}

pub(super) fn target_atoms(atoms: &Atoms, formats: &[ClipboardFormat]) -> Vec<Atom> {
    std::iter::once(atoms.TARGETS)
        .chain(
            targets::targets_to_offer(formats)
                .into_iter()
                .map(|target| atoms.atom(target)),
        )
        .collect()
}

struct Transfer {
    requestor: Window,
    property: Atom,
    kind: Atom,
    outgoing: Outgoing,
}

struct Server {
    conn: Arc<RustConnection>,
    atoms: Atoms,
    offer: SharedOffer,
    transfers: Vec<Transfer>,
    chunk: usize,
}

impl Server {
    fn current_offer(&self) -> Option<Arc<Offer>> {
        self.offer.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn handle(&mut self, event: &Event) {
        match event {
            Event::SelectionRequest(request) => self.answer(request),
            Event::SelectionClear(clear) if clear.selection == self.atoms.CLIPBOARD => {
                *self.offer.lock().unwrap_or_else(PoisonError::into_inner) = None;
            }
            Event::PropertyNotify(notify) if notify.state == Property::DELETE => {
                self.continue_transfer(notify.window, notify.atom);
            }
            _ => {}
        }
        if let Err(error) = self.conn.flush() {
            tracing::debug!(%error, "could not flush the clipboard answers");
        }
    }

    fn answer(&mut self, request: &SelectionRequestEvent) {
        let property = if request.property == x11rb::NONE {
            request.target
        } else {
            request.property
        };
        let served = request.selection == self.atoms.CLIPBOARD && self.serve(request, property);
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if served { property } else { x11rb::NONE },
        };
        if let Err(error) = self
            .conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, notify)
        {
            tracing::debug!(%error, "could not answer a clipboard request");
        }
    }

    fn serve(&mut self, request: &SelectionRequestEvent, property: Atom) -> bool {
        let Some(offer) = self.current_offer() else {
            return false;
        };
        match classify(&self.atoms, &offer.formats, request.target) {
            Wanted::Targets => self
                .conn
                .change_property32(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    AtomEnum::ATOM,
                    &target_atoms(&self.atoms, &offer.formats),
                )
                .is_ok(),
            Wanted::Data(target) => {
                let Some(bytes) = offer
                    .data(target.format())
                    .and_then(|data| targets::encode(&data, target))
                else {
                    return false;
                };
                self.send_data(request.requestor, property, target, bytes)
            }
            Wanted::Refused => false,
        }
    }

    fn send_data(&mut self, requestor: Window, property: Atom, target: Target, bytes: Vec<u8>) -> bool {
        let kind = self.atoms.atom(target);
        if bytes.len() <= self.chunk {
            return self
                .conn
                .change_property8(PropMode::REPLACE, requestor, property, kind, &bytes)
                .is_ok();
        }
        let announced = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        let watching = self
            .conn
            .change_window_attributes(
                requestor,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )
            .is_ok();
        let announced = watching
            && self
                .conn
                .change_property32(
                    PropMode::REPLACE,
                    requestor,
                    property,
                    self.atoms.INCR,
                    &[announced],
                )
                .is_ok();
        if announced {
            self.transfers
                .retain(|transfer| (transfer.requestor, transfer.property) != (requestor, property));
            self.transfers.push(Transfer {
                requestor,
                property,
                kind,
                outgoing: Outgoing::new(bytes, self.chunk),
            });
        }
        announced
    }

    fn continue_transfer(&mut self, requestor: Window, property: Atom) {
        let Some(index) = self
            .transfers
            .iter()
            .position(|transfer| (transfer.requestor, transfer.property) == (requestor, property))
        else {
            return;
        };
        let transfer = &mut self.transfers[index];
        let finished = match transfer.outgoing.next_chunk() {
            Some(chunk) => {
                let sent = self
                    .conn
                    .change_property8(PropMode::REPLACE, requestor, property, transfer.kind, chunk)
                    .is_ok();
                chunk.is_empty() || !sent
            }
            None => true,
        };
        if finished {
            self.transfers.remove(index);
            let _ = self.conn.change_window_attributes(
                requestor,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
            );
        }
    }
}

pub(super) struct Owner {
    conn: Arc<RustConnection>,
    window: Window,
    clipboard: Atom,
    offer: SharedOffer,
    _thread: EventThread,
}

impl Owner {
    pub(super) fn new(atoms: Atoms) -> Result<Self, LinuxError> {
        let session = Session::open(EventMask::NO_EVENT)?;
        let offer = SharedOffer::default();
        let mut server = Server {
            conn: Arc::clone(&session.conn),
            atoms,
            offer: Arc::clone(&offer),
            transfers: Vec::new(),
            chunk: chunk_size(session.conn.maximum_request_bytes()),
        };
        let thread = EventThread::spawn("x11-clipboard-owner", &session, move |event| {
            server.handle(&event);
            ControlFlow::Continue(())
        })?;
        Ok(Self {
            conn: session.conn,
            window: session.window,
            clipboard: atoms.CLIPBOARD,
            offer,
            _thread: thread,
        })
    }

    pub(super) fn window(&self) -> Window {
        self.window
    }

    pub(super) fn claim(&self, offer: Offer) -> Result<(), CallError> {
        let what = "claiming the clipboard";
        *self.offer.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(offer));
        self.conn
            .set_selection_owner(self.window, self.clipboard, x11rb::CURRENT_TIME)
            .map_err(failed(what))?;
        let owner = self
            .conn
            .get_selection_owner(self.clipboard)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?
            .owner;
        if owner == self.window {
            Ok(())
        } else {
            *self.offer.lock().unwrap_or_else(PoisonError::into_inner) = None;
            Err(LinuxError::failed(what, "another client kept the selection").into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::x11::clipboard::atoms::numbered;

    #[test]
    fn targets_requests_are_answered_with_the_offered_formats() {
        let atoms = numbered();
        assert_eq!(
            classify(&atoms, &[ClipboardFormat::Text], atoms.TARGETS),
            Wanted::Targets
        );
        assert_eq!(classify(&atoms, &[], atoms.TARGETS), Wanted::Targets);
    }

    #[test]
    fn data_requests_are_only_served_for_offered_formats() {
        let atoms = numbered();
        let formats = [ClipboardFormat::Text, ClipboardFormat::Png];
        assert_eq!(
            classify(&atoms, &formats, atoms.UTF8_STRING),
            Wanted::Data(Target::Utf8String)
        );
        assert_eq!(
            classify(&atoms, &formats, atoms.STRING),
            Wanted::Data(Target::Latin1String)
        );
        assert_eq!(
            classify(&atoms, &formats, atoms.IMAGE_PNG),
            Wanted::Data(Target::Png)
        );
        assert_eq!(classify(&atoms, &formats, atoms.TEXT_HTML), Wanted::Refused);
        assert_eq!(classify(&atoms, &formats, atoms.INCR), Wanted::Refused);
        assert_eq!(classify(&atoms, &formats, 9999), Wanted::Refused);
    }

    #[test]
    fn the_targets_list_starts_with_targets_and_has_every_alias() {
        let atoms = numbered();
        assert_eq!(
            target_atoms(&atoms, &[ClipboardFormat::Files, ClipboardFormat::Text]),
            [
                atoms.TARGETS,
                atoms.TEXT_URI_LIST,
                atoms.UTF8_STRING,
                atoms.TEXT_PLAIN_UTF8,
                atoms.STRING
            ]
        );
        assert_eq!(target_atoms(&atoms, &[]), [atoms.TARGETS]);
    }
}
