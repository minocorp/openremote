mod atoms;
mod incr;
mod owner;
mod requestor;
mod targets;

use std::{
    ops::ControlFlow,
    sync::{Arc, Mutex, PoisonError},
};

use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::EventMask,
    },
};

use self::{
    atoms::Atoms,
    owner::{Offer, Owner, Source},
    requestor::Requestor,
};
use super::connection::{EventThread, Session, failed};
use crate::error::LinuxError;

pub(super) struct X11Clipboard {
    requestor: Arc<Mutex<Requestor>>,
    owner: Owner,
    atoms: Atoms,
    watcher: Option<EventThread>,
}

impl X11Clipboard {
    pub(super) fn new() -> Result<Self, LinuxError> {
        let requestor = Requestor::new()?;
        let atoms = requestor.atoms();
        Ok(Self {
            requestor: Arc::new(Mutex::new(requestor)),
            owner: Owner::new(atoms)?,
            atoms,
            watcher: None,
        })
    }

    fn watch_selection(&self, sink: Box<dyn ClipboardSink>) -> Result<EventThread, LinuxError> {
        let what = "watching the clipboard";
        let session = Session::open(EventMask::NO_EVENT)?;
        session.require("XFIXES")?;
        session
            .conn
            .xfixes_query_version(5, 0)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?;
        session
            .conn
            .xfixes_select_selection_input(
                session.window,
                self.atoms.CLIPBOARD,
                SelectionEventMask::SET_SELECTION_OWNER
                    | SelectionEventMask::SELECTION_WINDOW_DESTROY
                    | SelectionEventMask::SELECTION_CLIENT_CLOSE,
            )
            .map_err(failed(what))?;
        session.conn.flush().map_err(failed(what))?;
        let (requestor, own_window, clipboard) = (
            Arc::clone(&self.requestor),
            self.owner.window(),
            self.atoms.CLIPBOARD,
        );
        EventThread::spawn("x11-clipboard-watch", &session, move |event| {
            if let Event::XfixesSelectionNotify(change) = event
                && change.selection == clipboard
                && change.owner != own_window
            {
                if change.owner == x11rb::NONE {
                    sink.changed(Vec::new());
                } else {
                    let targets = requestor.lock().unwrap_or_else(PoisonError::into_inner).targets();
                    match targets {
                        Ok(targets) => sink.changed(targets::formats_of(&targets)),
                        Err(error) => tracing::debug!(%error, "could not read the clipboard targets"),
                    }
                }
            }
            ControlFlow::Continue(())
        })
    }
}

fn distinct(formats: &[ClipboardFormat]) -> Vec<ClipboardFormat> {
    let mut distinct = Vec::new();
    for &format in formats {
        if !distinct.contains(&format) {
            distinct.push(format);
        }
    }
    distinct
}

impl ClipboardBackend for X11Clipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        self.watcher = None;
        self.watcher = Some(self.watch_selection(sink)?);
        Ok(())
    }

    fn unwatch(&mut self) {
        self.watcher = None;
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.requestor
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .read(format)
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        let formats = distinct(formats);
        if formats.is_empty() {
            return Err(CallError::Failed("there is nothing to offer".to_owned()));
        }
        self.owner.claim(Offer {
            formats,
            source: Source::Provider(provider),
        })
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let formats = distinct(&items.iter().map(ClipboardData::format).collect::<Vec<_>>());
        if formats.is_empty() {
            return Err(CallError::Failed("there is nothing to write".to_owned()));
        }
        self.owner.claim(Offer {
            formats,
            source: Source::Ready(items.to_vec()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_formats_are_listed_once_in_their_given_order() {
        use ClipboardFormat::{Html, Png, Text};
        assert_eq!(distinct(&[Png, Text, Png, Html, Text]), [Png, Text, Html]);
        assert_eq!(distinct(&[]), Vec::<ClipboardFormat>::new());
    }
}
