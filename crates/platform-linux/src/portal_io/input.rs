use std::sync::{Arc, Mutex, PoisonError, Weak};

use openremote_media::{CallError, HostInput, InputBackend, InputPolicy};

use super::link::Link;
use super::plan::{Emit, plan};
use super::regions::Area;
use crate::desktop::portal::{Portal, PortalSession};
use crate::keys::{HeldKeys, evdev_button, evdev_key, os_repeat_policy};
use crate::pointer::Region;
use crate::wlroots::WaylandOutputs;

struct Linked {
    session: Weak<PortalSession>,
    link: Arc<Link>,
}

pub(crate) struct EisInput {
    portal: Arc<Portal>,
    outputs: Arc<WaylandOutputs>,
    linked: Arc<Mutex<Option<Linked>>>,
    held: HeldKeys,
}

fn stream_areas(session: &PortalSession) -> Vec<Area> {
    session
        .streams()
        .iter()
        .filter_map(|stream| {
            let ((x, y), (w, h)) = stream.position.zip(stream.size)?;
            Some(Area {
                rect: Region {
                    x,
                    y,
                    w: u32::try_from(w).ok()?,
                    h: u32::try_from(h).ok()?,
                },
                mapping_id: stream.mapping_id.clone(),
            })
        })
        .collect()
}

fn connect(linked: &Mutex<Option<Linked>>, session: &Arc<PortalSession>) -> Option<Arc<Link>> {
    let mut linked = linked.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = linked
        .as_ref()
        .filter(|known| known.session.ptr_eq(&Arc::downgrade(session)))
    {
        return Some(Arc::clone(&known.link));
    }
    *linked = None;
    let eis = session.take_eis()?;
    match Link::start(stream_areas(session), eis) {
        Ok(link) => {
            *linked = Some(Linked {
                session: Arc::downgrade(session),
                link: Arc::clone(&link),
            });
            Some(link)
        }
        Err(error) => {
            tracing::warn!(%error, "connecting to the input server failed");
            None
        }
    }
}

impl EisInput {
    pub(crate) fn new(portal: Arc<Portal>, outputs: Arc<WaylandOutputs>) -> Self {
        let linked = Arc::new(Mutex::new(None));
        let listener_linked = Arc::clone(&linked);
        portal.on_open(Box::new(move |session| {
            connect(&listener_linked, session);
        }));
        Self {
            portal,
            outputs,
            linked,
            held: HeldKeys::default(),
        }
    }

    fn link(&self) -> Result<Arc<Link>, CallError> {
        let session = self.portal.current().ok_or(CallError::Disconnected)?;
        let link = connect(&self.linked, &session).ok_or(CallError::Disconnected)?;
        link.wait_for_devices()?;
        Ok(link)
    }
}

impl InputBackend for EisInput {
    fn policy(&self) -> InputPolicy {
        os_repeat_policy()
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        let emits = plan(input);
        if emits.is_empty() {
            return Ok(());
        }
        let link = self.link()?;
        link.deliver(&self.outputs.current(), &emits)?;
        match *input {
            HostInput::Key { usage, down } => self.held.key(usage, down),
            HostInput::Button { button, down, .. } => self.held.button(button, down),
            HostInput::Scroll { .. } | HostInput::PointerMove(_) => {}
        }
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        self.link()?.type_text(text)
    }

    fn release_all(&mut self) {
        let (keys, buttons) = self.held.take();
        let releases: Vec<Emit> = keys
            .into_iter()
            .filter_map(evdev_key)
            .map(|code| Emit::Key { code, down: false })
            .chain(buttons.into_iter().map(|button| Emit::Button {
                code: evdev_button(button),
                down: false,
            }))
            .collect();
        if releases.is_empty() {
            return;
        }
        let delivered = self
            .link()
            .and_then(|link| link.deliver(&self.outputs.current(), &releases));
        if let Err(error) = delivered {
            tracing::debug!(%error, "releasing the held input failed");
        }
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}
