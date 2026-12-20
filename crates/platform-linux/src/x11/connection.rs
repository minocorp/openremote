use std::{
    fmt::Display,
    ops::ControlFlow,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        xproto::{ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, WindowClass},
    },
    rust_connection::RustConnection,
};

use crate::error::LinuxError;

pub(super) type Window = u32;

pub(super) fn failed<E: Display>(what: &'static str) -> impl Fn(E) -> LinuxError {
    move |error| LinuxError::failed(what, error)
}

#[derive(Debug)]
pub(super) struct Session {
    pub(super) conn: Arc<RustConnection>,
    pub(super) root: Window,
    pub(super) window: Window,
}

impl Session {
    pub(super) fn open(events: EventMask) -> Result<Self, LinuxError> {
        let (conn, screen) = RustConnection::connect(None).map_err(failed("connecting to the X server"))?;
        let root = conn
            .setup()
            .roots
            .get(screen)
            .map(|root| root.root)
            .ok_or(LinuxError::Unavailable("an X screen"))?;
        let window = conn.generate_id().map_err(failed("allocating an X id"))?;
        conn.create_window(
            0,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new().event_mask(events),
        )
        .map_err(failed("creating the helper window"))?
        .check()
        .map_err(failed("creating the helper window"))?;
        Ok(Self {
            conn: Arc::new(conn),
            root,
            window,
        })
    }

    pub(super) fn require(&self, extension: &'static str) -> Result<(), LinuxError> {
        match self.conn.extension_information(extension) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(LinuxError::Unavailable(extension)),
            Err(error) => Err(LinuxError::failed("asking for X extensions", error)),
        }
    }
}

#[derive(Debug)]
pub(super) struct EventThread {
    stop: Arc<AtomicBool>,
    conn: Arc<RustConnection>,
    window: Window,
    join: Option<JoinHandle<()>>,
}

impl EventThread {
    pub(super) fn spawn(
        name: &str,
        session: &Session,
        mut handle: impl FnMut(Event) -> ControlFlow<()> + Send + 'static,
    ) -> Result<Self, LinuxError> {
        let stop = Arc::new(AtomicBool::new(false));
        let conn = Arc::clone(&session.conn);
        let join = std::thread::Builder::new().name(name.to_owned()).spawn({
            let stop = Arc::clone(&stop);
            let conn = Arc::clone(&conn);
            move || {
                while let Ok(event) = conn.wait_for_event() {
                    if stop.load(Ordering::Acquire) || handle(event).is_break() {
                        break;
                    }
                }
            }
        })?;
        Ok(Self {
            stop,
            conn,
            window: session.window,
            join: Some(join),
        })
    }
}

impl Drop for EventThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let wake = ClientMessageEvent::new(
            32,
            self.window,
            u32::from(x11rb::protocol::xproto::AtomEnum::STRING),
            [0u32; 5],
        );
        let sent = self
            .conn
            .send_event(false, self.window, EventMask::NO_EVENT, wake);
        if sent.is_ok()
            && self.conn.flush().is_ok()
            && let Some(join) = self.join.take()
            && join.join().is_err()
        {
            tracing::warn!("an X event thread panicked");
        }
    }
}
