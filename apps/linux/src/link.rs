use std::{cell::RefCell, rc::Rc, sync::Arc};

use openremote_app::Core;
use openremote_media::{Size, Surface};
use openremote_platform_linux::GtkPresenterFactory;
use openremote_proto::ui;

struct Live {
    core: Core,
    presenters: Arc<GtkPresenterFactory>,
}

#[derive(Clone)]
pub(crate) struct Link(Rc<RefCell<Option<Live>>>);

impl Link {
    pub(crate) fn live(core: Core, presenters: Arc<GtkPresenterFactory>) -> Self {
        Self(Rc::new(RefCell::new(Some(Live { core, presenters }))))
    }

    pub(crate) fn fixture() -> Self {
        Self(Rc::new(RefCell::new(None)))
    }

    pub(crate) fn send(&self, intent: ui::intent::Intent) {
        if let Some(live) = self.0.borrow().as_ref() {
            live.core.send(ui::Intent { intent: Some(intent) });
        } else {
            tracing::info!(?intent, "the fixture ignores an intent");
        }
    }

    pub(crate) fn input(&self, session: u64, input: ui::input::Input) {
        if let Some(live) = self.0.borrow().as_ref() {
            live.core.input(session, ui::Input { input: Some(input) });
        }
    }

    pub(crate) fn attach(
        &self,
        session: u64,
        picture: &gtk::Picture,
        size: Size,
        scale_milli: u32,
    ) -> Option<usize> {
        let borrowed = self.0.borrow();
        let live = borrowed.as_ref()?;
        let handle = live.presenters.adopt(picture);
        let surface = Surface {
            handle,
            size,
            scale_milli,
        };
        match live.core.attach_surface(session, surface) {
            Ok(()) => Some(handle),
            Err(error) => {
                tracing::warn!(%error, session, "the session surface was not attached");
                live.presenters.forget(handle);
                None
            }
        }
    }

    pub(crate) fn resize(&self, session: u64, size: Size, scale_milli: u32) {
        if let Some(live) = self.0.borrow().as_ref() {
            live.core.resize_surface(session, size, scale_milli);
        }
    }

    pub(crate) fn detach(&self, session: u64, handle: usize) {
        if let Some(live) = self.0.borrow().as_ref() {
            live.core.detach_surface(session);
            live.presenters.forget(handle);
        }
    }

    pub(crate) fn shutdown(&self) {
        if let Some(live) = self.0.borrow_mut().take() {
            live.core.shutdown();
        }
    }
}
