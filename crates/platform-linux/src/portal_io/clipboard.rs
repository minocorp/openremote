use std::os::fd::OwnedFd;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use ashpd::desktop::clipboard::{Clipboard, SetSelectionOptions};
use ashpd::desktop::remote_desktop::RemoteDesktop;
use futures::StreamExt;
use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};
use tokio::sync::oneshot;

use super::pipe;
use super::transfer::{Change, Content, Published, Transfer, classify, mime_to_read};
use crate::bus::Bus;
use crate::desktop::portal::{Portal, PortalSession};
use crate::error::LinuxError;
use crate::mime::{decode, encode};

const CLIPBOARD_WAIT: Duration = Duration::from_secs(10);
const MAX_CLIPBOARD_BYTES: usize = 256 << 20;

struct Watching {
    session: Weak<PortalSession>,
    _stop: oneshot::Sender<()>,
}

#[derive(Default)]
struct State {
    sink: Option<Arc<dyn ClipboardSink>>,
    selection: Option<Vec<String>>,
    published: Option<Published>,
    watching: Option<Watching>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
}

pub(crate) struct PortalClipboard {
    portal: Arc<Portal>,
    shared: Arc<Shared>,
}

async fn proxy(session: &PortalSession) -> Result<Clipboard, LinuxError> {
    Clipboard::with_connection(session.connection().clone())
        .await
        .map_err(|error| LinuxError::failed("the Clipboard portal", error))
}

fn remote(session: &PortalSession) -> Result<&ashpd::desktop::Session<RemoteDesktop>, LinuxError> {
    session
        .session()
        .ok_or(LinuxError::Unavailable("the RemoteDesktop session"))
}

async fn set_selection(session: Arc<PortalSession>, mimes: Vec<String>) -> Result<(), LinuxError> {
    let mimes: Vec<&str> = mimes.iter().map(String::as_str).collect();
    proxy(&session)
        .await?
        .set_selection(
            remote(&session)?,
            SetSelectionOptions::default().set_mime_types(&mimes),
        )
        .await
        .map_err(|error| LinuxError::failed("Clipboard.SetSelection", error))
}

async fn selection_read(session: Arc<PortalSession>, mime: String) -> Result<OwnedFd, LinuxError> {
    let fd = proxy(&session)
        .await?
        .selection_read(remote(&session)?, &mime)
        .await
        .map_err(|error| LinuxError::failed("Clipboard.SelectionRead", error))?;
    Ok(fd.into())
}

async fn selection_write(session: Arc<PortalSession>, serial: u32) -> Result<OwnedFd, LinuxError> {
    let fd = proxy(&session)
        .await?
        .selection_write(remote(&session)?, serial)
        .await
        .map_err(|error| LinuxError::failed("Clipboard.SelectionWrite", error))?;
    Ok(fd.into())
}

async fn selection_write_done(
    session: Arc<PortalSession>,
    serial: u32,
    success: bool,
) -> Result<(), LinuxError> {
    proxy(&session)
        .await?
        .selection_write_done(remote(&session)?, serial, success)
        .await
        .map_err(|error| LinuxError::failed("Clipboard.SelectionWriteDone", error))
}

async fn watch(
    session: Weak<PortalSession>,
    connection: zbus::Connection,
    shared: Arc<Shared>,
    mut stopped: oneshot::Receiver<()>,
) {
    let clipboard = match Clipboard::with_connection(connection).await {
        Ok(clipboard) => clipboard,
        Err(error) => {
            tracing::warn!(%error, "the Clipboard portal is unavailable");
            return;
        }
    };
    let (owners, transfers) = futures::join!(
        clipboard.receive_selection_owner_changed::<RemoteDesktop>(),
        clipboard.receive_selection_transfer::<RemoteDesktop>()
    );
    let (Ok(owners), Ok(transfers)) = (owners, transfers) else {
        tracing::warn!("listening to the clipboard selection failed");
        return;
    };
    let mut owners = pin!(owners);
    let mut transfers = pin!(transfers);
    loop {
        tokio::select! {
            _ = &mut stopped => break,
            Some((_, change)) = owners.next() => {
                if session.strong_count() == 0 {
                    break;
                }
                shared.owner_changed(change.session_is_owner(), change.mime_types());
            }
            Some((_, mime, serial)) = transfers.next() => {
                if session.strong_count() == 0 {
                    break;
                }
                shared.transfer(&session, &mime, serial);
            }
            else => break,
        }
    }
}

fn serve(session: &Weak<PortalSession>, serial: u32, request: Option<Transfer>) {
    let Some(session) = session.upgrade() else {
        return;
    };
    let delivered = request
        .ok_or(CallError::NotFound)
        .and_then(|transfer| transfer.content.provide(transfer.format))
        .and_then(|data| write_out(&session, serial, &encode(&data)));
    if let Err(error) = &delivered {
        tracing::debug!(%error, "answering a clipboard transfer failed");
    }
    let done =
        Bus::shared().and_then(|bus| bus.run(selection_write_done(session, serial, delivered.is_ok())));
    if let Err(error) = done {
        tracing::debug!(%error, "finishing a clipboard transfer failed");
    }
}

fn write_out(session: &Arc<PortalSession>, serial: u32, bytes: &[u8]) -> Result<(), CallError> {
    let fd = Bus::shared()?.run(selection_write(Arc::clone(session), serial))?;
    pipe::write_all(&fd, bytes, CLIPBOARD_WAIT)
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn attach(self: &Arc<Self>, session: &Arc<PortalSession>) {
        if !session.clipboard_enabled() {
            return;
        }
        let mut state = self.lock();
        let weak = Arc::downgrade(session);
        if state
            .watching
            .as_ref()
            .is_some_and(|known| known.session.ptr_eq(&weak))
        {
            return;
        }
        let (stop, stopped) = oneshot::channel();
        state.watching = Some(Watching {
            session: weak.clone(),
            _stop: stop,
        });
        state.selection = None;
        state.published = None;
        drop(state);
        match Bus::shared() {
            Ok(bus) => bus.spawn_task(watch(
                weak,
                session.connection().clone(),
                Arc::clone(self),
                stopped,
            )),
            Err(error) => tracing::warn!(%error, "watching the clipboard is unavailable"),
        }
    }

    fn owner_changed(&self, session_is_owner: Option<bool>, mimes: &[String]) {
        let (sink, formats) = {
            let mut state = self.lock();
            let change = classify(state.published.as_ref(), session_is_owner, mimes);
            state.selection = Some(mimes.to_vec());
            match change {
                Change::Ours => return,
                Change::Foreign(formats) => {
                    state.published = None;
                    (state.sink.clone(), formats)
                }
            }
        };
        if let Some(sink) = sink {
            sink.changed(formats);
        }
    }

    fn transfer(&self, session: &Weak<PortalSession>, mime: &str, serial: u32) {
        let request = self
            .lock()
            .published
            .as_ref()
            .and_then(|published| published.request(mime));
        let session = session.clone();
        let spawned = thread::Builder::new()
            .name("openremote-clipboard-transfer".into())
            .spawn(move || serve(&session, serial, request));
        if let Err(error) = spawned {
            tracing::warn!(%error, "answering a clipboard transfer failed to start");
        }
    }
}

impl PortalClipboard {
    pub(crate) fn new(portal: Arc<Portal>) -> Self {
        let shared = Arc::new(Shared::default());
        let listener = Arc::clone(&shared);
        portal.on_open(Box::new(move |session| listener.attach(session)));
        Self { portal, shared }
    }

    fn session(&self) -> Result<Arc<PortalSession>, CallError> {
        let session = self.portal.current().ok_or(CallError::Unsupported)?;
        if !session.clipboard_enabled() {
            return Err(CallError::Unsupported);
        }
        self.shared.attach(&session);
        Ok(session)
    }

    fn publish(&self, formats: Vec<ClipboardFormat>, content: Content) -> Result<(), CallError> {
        let session = self.session()?;
        let published = Published::new(formats, content);
        let mimes = published.mimes.clone();
        self.shared.lock().published = Some(published);
        let set = Bus::shared().and_then(|bus| bus.run(set_selection(session, mimes)));
        if set.is_err() {
            self.shared.lock().published = None;
        }
        set.map_err(CallError::from)
    }
}

impl ClipboardBackend for PortalClipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        self.shared.lock().sink = Some(Arc::from(sink));
        match self.portal.current() {
            Some(_) => self.session().map(drop),
            None => Ok(()),
        }
    }

    fn unwatch(&mut self) {
        self.shared.lock().sink = None;
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        let session = self.session()?;
        let mime =
            mime_to_read(self.shared.lock().selection.as_deref(), format).ok_or(CallError::NotFound)?;
        let fd = Bus::shared()?.run(selection_read(session, mime))?;
        decode(format, pipe::read_all(&fd, MAX_CLIPBOARD_BYTES, CLIPBOARD_WAIT)?)
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        self.publish(formats.to_vec(), Content::Promised(Arc::from(provider)))
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let formats = items.iter().map(ClipboardData::format).collect();
        self.publish(formats, Content::Written(Arc::from(items)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<Vec<ClipboardFormat>>>);

    impl ClipboardSink for Recorder {
        fn changed(&self, formats: Vec<ClipboardFormat>) {
            self.0.lock().unwrap().push(formats);
        }
    }

    struct Nothing;

    impl ClipboardProvider for Nothing {
        fn provide(&self, _: ClipboardFormat) -> Result<ClipboardData, CallError> {
            Err(CallError::NotFound)
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn watched() -> (Shared, Arc<Recorder>) {
        let shared = Shared::default();
        let recorder = Arc::new(Recorder::default());
        shared.lock().sink = Some(Arc::<Recorder>::clone(&recorder));
        (shared, recorder)
    }

    #[test]
    fn a_selection_of_another_application_is_reported_and_remembered() {
        let (shared, recorder) = watched();
        shared.owner_changed(Some(false), &strings(&["text/plain", "image/png"]));
        assert_eq!(
            *recorder.0.lock().unwrap(),
            vec![vec![ClipboardFormat::Text, ClipboardFormat::Png]]
        );
        assert_eq!(
            shared.lock().selection,
            Some(strings(&["text/plain", "image/png"]))
        );
    }

    #[test]
    fn our_own_selection_is_remembered_but_never_reported() {
        let (shared, recorder) = watched();
        shared.lock().published = Some(Published::new(
            vec![ClipboardFormat::Text],
            Content::Promised(Arc::new(Nothing)),
        ));
        shared.owner_changed(
            None,
            &strings(&["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"]),
        );
        assert!(recorder.0.lock().unwrap().is_empty());
        assert!(shared.lock().published.is_some());
    }

    #[test]
    fn another_application_taking_the_selection_cancels_our_promise() {
        let (shared, _recorder) = watched();
        shared.lock().published = Some(Published::new(
            vec![ClipboardFormat::Text],
            Content::Promised(Arc::new(Nothing)),
        ));
        shared.owner_changed(Some(false), &strings(&["text/html"]));
        assert!(shared.lock().published.is_none());
    }

    #[test]
    fn a_change_without_a_watcher_is_only_remembered() {
        let shared = Shared::default();
        shared.owner_changed(Some(false), &strings(&["text/html"]));
        assert_eq!(shared.lock().selection, Some(strings(&["text/html"])));
    }
}
