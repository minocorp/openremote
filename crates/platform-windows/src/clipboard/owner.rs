use std::sync::mpsc::Receiver;

use openremote_media::{CallError, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener},
    UI::WindowsAndMessaging::{
        WM_APP, WM_CLIPBOARDUPDATE, WM_DESTROYCLIPBOARD, WM_RENDERALLFORMATS, WM_RENDERFORMAT,
    },
};

use super::{
    codec::{Native, present},
    ids::NativeIds,
    session::{self, Session},
};
use crate::{
    error::{OsContext, WindowsError},
    win::window::WindowHandler,
};

pub(crate) const RUN_JOBS: u32 = WM_APP;

pub(crate) type Job = Box<dyn FnOnce(&mut Owner, HWND) + Send>;

pub(crate) struct Owner {
    jobs: Receiver<Job>,
    ids: NativeIds,
    sink: Option<Box<dyn ClipboardSink>>,
    promise: Option<Promise>,
}

struct Promise {
    formats: Vec<ClipboardFormat>,
    provider: Box<dyn ClipboardProvider>,
}

impl Owner {
    pub(crate) fn new(jobs: Receiver<Job>) -> Self {
        Self {
            jobs,
            ids: NativeIds::register(),
            sink: None,
            promise: None,
        }
    }

    pub(crate) fn watch(&mut self, sink: Box<dyn ClipboardSink>) {
        self.sink = Some(sink);
    }

    pub(crate) fn unwatch(&mut self) {
        self.sink = None;
    }

    pub(crate) fn read(&self, window: HWND, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        if let Some(provider) = self.own_provider(window, format) {
            return provider.provide(format);
        }
        let session = Session::open(window)?;
        Native::readable(format)
            .iter()
            .find_map(|&native| native.decode(&session.get(self.ids.id(native))?))
            .ok_or(CallError::NotFound)
    }

    pub(crate) fn promise(
        &mut self,
        window: HWND,
        formats: Vec<ClipboardFormat>,
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), WindowsError> {
        let session = Session::open(window)?;
        session.empty()?;
        self.promise = None;
        for &format in &formats {
            for &native in Native::offered(format) {
                session.promise(self.ids.id(native));
            }
        }
        self.promise = Some(Promise { formats, provider });
        Ok(())
    }

    pub(crate) fn write(&mut self, window: HWND, items: &[ClipboardData]) -> Result<(), WindowsError> {
        let session = Session::open(window)?;
        session.empty()?;
        self.promise = None;
        for item in items {
            for &native in Native::offered(item.format()) {
                if let Some(bytes) = native.encode(item) {
                    session.set(self.ids.id(native), &bytes)?;
                }
            }
        }
        Ok(())
    }

    fn own_provider(&self, window: HWND, format: ClipboardFormat) -> Option<&dyn ClipboardProvider> {
        self.promise
            .as_ref()
            .filter(|promise| promise.formats.contains(&format) && session::is_owned_by(window))
            .map(|promise| promise.provider.as_ref())
    }

    fn run_jobs(&mut self, window: HWND) {
        while let Ok(job) = self.jobs.try_recv() {
            job(self, window);
        }
    }

    fn notify(&self, window: HWND) {
        let Some(sink) = &self.sink else {
            return;
        };
        if session::is_owned_by(window) {
            return;
        }
        sink.changed(present(|native| session::is_available(self.ids.id(native))));
    }

    fn render(&self, id: u32) {
        if let Err(error) = self.try_render(id) {
            tracing::warn!(%error, "could not render a promised clipboard format");
        }
    }

    fn try_render(&self, id: u32) -> Result<(), CallError> {
        let (Some(native), Some(promise)) = (self.ids.native(id), &self.promise) else {
            return Ok(());
        };
        let format = native.format();
        if !promise.formats.contains(&format) {
            return Ok(());
        }
        let data = promise.provider.provide(format)?;
        let bytes = native.encode(&data).ok_or(CallError::NotFound)?;
        session::set_data(id, &bytes)?;
        Ok(())
    }

    fn render_all(&self, window: HWND) {
        let Some(promise) = &self.promise else {
            return;
        };
        let Ok(_session) = Session::open(window) else {
            return;
        };
        if !session::is_owned_by(window) {
            return;
        }
        for &format in &promise.formats {
            for &native in Native::offered(format) {
                self.render(self.ids.id(native));
            }
        }
    }
}

impl WindowHandler for Owner {
    fn created(&mut self, window: HWND) -> Result<(), WindowsError> {
        unsafe { AddClipboardFormatListener(window) }.os("AddClipboardFormatListener")
    }

    fn message(&mut self, window: HWND, message: u32, wparam: WPARAM, _lparam: LPARAM) -> Option<LRESULT> {
        match message {
            RUN_JOBS => self.run_jobs(window),
            WM_CLIPBOARDUPDATE => self.notify(window),
            WM_RENDERFORMAT => self.render(u32::try_from(wparam.0).unwrap_or_default()),
            WM_RENDERALLFORMATS => self.render_all(window),
            WM_DESTROYCLIPBOARD => self.promise = None,
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn destroying(&mut self, window: HWND) {
        unsafe { RemoveClipboardFormatListener(window) }.ok();
    }
}
