#![allow(unsafe_code)]

use std::{
    collections::HashMap,
    os::fd::AsRawFd,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

use gtk4::{
    gdk::{self, prelude::*},
    glib::{self, MainContext, SendWeakRef},
    prelude::*,
};
use openremote_media::{CallError, Presenter, PresenterFactory, PresenterSink, Size, Surface};

use super::{
    gpu::Gpu,
    modifiers::{self, ABGR8888},
    presenter::MediaPresenter,
    render::Target,
    slots::Claim,
};
use crate::error::LinuxError;

pub(super) type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone)]
struct Widget {
    picture: SendWeakRef<gtk4::Picture>,
    modifiers: Vec<u64>,
}

#[derive(Debug)]
pub struct GtkPresenterFactory {
    gpu: Arc<Gpu>,
    widgets: Mutex<HashMap<usize, Widget>>,
    next_handle: AtomicUsize,
}

impl GtkPresenterFactory {
    pub fn new() -> Result<Self, LinuxError> {
        Ok(Self {
            gpu: Gpu::shared()?,
            widgets: Mutex::new(HashMap::new()),
            next_handle: AtomicUsize::new(1),
        })
    }

    pub fn adopt(&self, picture: &gtk4::Picture) -> usize {
        picture.set_can_shrink(true);
        picture.set_content_fit(gtk4::ContentFit::Fill);
        let formats = picture.display().dmabuf_formats();
        let display_formats: Vec<(u32, u64)> = (0..formats.n_formats())
            .map(|index| formats.format(index))
            .collect();
        let handle = self.next_handle.fetch_add(1, Ordering::Relaxed);
        self.widgets().insert(
            handle,
            Widget {
                picture: SendWeakRef::from(picture.downgrade()),
                modifiers: modifiers::shared_modifiers(self.gpu.modifiers(), &display_formats),
            },
        );
        handle
    }

    pub fn forget(&self, handle: usize) {
        self.widgets().remove(&handle);
    }

    fn widgets(&self) -> std::sync::MutexGuard<'_, HashMap<usize, Widget>> {
        self.widgets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl PresenterFactory for GtkPresenterFactory {
    fn create(
        &self,
        surface: Surface,
        sink: Box<dyn PresenterSink>,
    ) -> Result<Box<dyn Presenter>, CallError> {
        let widget = self
            .widgets()
            .get(&surface.handle)
            .cloned()
            .ok_or(CallError::NotFound)?;
        let handoff = Handoff {
            picture: widget.picture,
            latest: Arc::default(),
        };
        let presenter = MediaPresenter::spawn(
            Arc::clone(&self.gpu),
            handoff,
            widget.modifiers,
            surface,
            Arc::from(sink),
        )?;
        Ok(Box::new(presenter))
    }
}

#[derive(Debug)]
struct MemoryFrame {
    size: Size,
    rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub(super) struct Handoff {
    picture: SendWeakRef<gtk4::Picture>,
    latest: Arc<Mutex<Option<MemoryFrame>>>,
}

impl Handoff {
    pub(super) fn dmabuf(&self, target: Arc<Target>, claim: Claim, wake: Wake) {
        let picture = self.picture.clone();
        MainContext::default().invoke(move || show_dmabuf(&picture, target, claim, wake));
    }

    pub(super) fn memory(&self, size: Size, rgba: Vec<u8>) {
        let replaced = self
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(MemoryFrame { size, rgba })
            .is_some();
        if !replaced {
            let picture = self.picture.clone();
            let latest = Arc::clone(&self.latest);
            MainContext::default().invoke(move || show_memory(&picture, &latest));
        }
    }
}

fn show_dmabuf(picture: &SendWeakRef<gtk4::Picture>, target: Arc<Target>, claim: Claim, wake: Wake) {
    let Some(picture) = picture.upgrade() else {
        return;
    };
    let Some(export) = target.export() else {
        return;
    };
    let (fd, modifier, offset, stride) = (
        export.fd.as_raw_fd(),
        export.modifier,
        export.offset,
        export.stride,
    );
    let size = target.size();
    let builder = gdk::DmabufTextureBuilder::new()
        .set_display(&picture.display())
        .set_width(size.w)
        .set_height(size.h)
        .set_fourcc(ABGR8888)
        .set_modifier(modifier)
        .set_n_planes(1)
        .set_offset(0, offset)
        .set_stride(0, stride);
    let release = move || {
        drop(claim);
        drop(target);
        wake();
    };
    match unsafe { builder.set_fd(0, fd).build_with_release_func(release) } {
        Ok(texture) => picture.set_paintable(Some(&texture)),
        Err(error) => tracing::warn!(%error, "GDK refused the dmabuf texture"),
    }
}

fn show_memory(picture: &SendWeakRef<gtk4::Picture>, latest: &Mutex<Option<MemoryFrame>>) {
    let Some(frame) = latest.lock().unwrap_or_else(PoisonError::into_inner).take() else {
        return;
    };
    let Some(picture) = picture.upgrade() else {
        return;
    };
    let texture = gdk::MemoryTexture::new(
        i32::try_from(frame.size.w).unwrap_or(i32::MAX),
        i32::try_from(frame.size.h).unwrap_or(i32::MAX),
        gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &glib::Bytes::from_owned(frame.rgba),
        frame.size.w as usize * 4,
    );
    picture.set_paintable(Some(&texture));
}
