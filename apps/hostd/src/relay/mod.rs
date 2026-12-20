mod audio;
mod clipboard;
mod display;
mod forward;
mod input;
mod seat;
mod stream;
mod system;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use openremote_media::{
    AudioBackend, ClipboardBackend, DisplayBackend, InputBackend, StreamBackend, SystemBackend,
};
use parking_lot::Mutex;
use tokio::sync::watch;

use self::{
    audio::{AudioSlot, RelayedAudio},
    clipboard::{ClipboardSlot, RelayedClipboard},
    display::{DisplaySlot, RelayedDisplays},
    input::RelayedInput,
    seat::Seat,
    stream::{RelayedStream, StreamSlot},
    system::{RelayedSystem, SystemSlot},
};

pub(crate) struct Backends {
    pub(crate) stream: Box<dyn StreamBackend>,
    pub(crate) input: Box<dyn InputBackend>,
    pub(crate) displays: Box<dyn DisplayBackend>,
    pub(crate) audio: Box<dyn AudioBackend>,
    pub(crate) clipboard: Box<dyn ClipboardBackend>,
    pub(crate) system: Box<dyn SystemBackend>,
}

#[derive(Clone)]
pub(crate) struct Relay {
    stream: Arc<Mutex<StreamSlot>>,
    input: Arc<Mutex<Seat<dyn InputBackend>>>,
    displays: Arc<Mutex<DisplaySlot>>,
    audio: Arc<Mutex<AudioSlot>>,
    clipboard: Arc<Mutex<ClipboardSlot>>,
    system: Arc<Mutex<SystemSlot>>,
    attached: Arc<watch::Sender<bool>>,
}

impl Relay {
    pub(crate) fn new() -> Self {
        Self {
            stream: Arc::default(),
            input: Arc::default(),
            displays: Arc::default(),
            audio: Arc::default(),
            clipboard: Arc::default(),
            system: Arc::default(),
            attached: Arc::new(watch::Sender::new(false)),
        }
    }

    pub(crate) fn backends(&self) -> Backends {
        Backends {
            stream: Box::new(RelayedStream(Arc::clone(&self.stream))),
            input: Box::new(RelayedInput(Arc::clone(&self.input))),
            displays: Box::new(RelayedDisplays(Arc::clone(&self.displays))),
            audio: Box::new(RelayedAudio(Arc::clone(&self.audio))),
            clipboard: Box::new(RelayedClipboard(Arc::clone(&self.clipboard))),
            system: Box::new(RelayedSystem(Arc::clone(&self.system))),
        }
    }

    pub(crate) fn attach(&self, agent: Backends) {
        self.input.lock().seat(agent.input);
        self.displays.lock().attach(agent.displays);
        self.system.lock().attach(agent.system);
        self.clipboard.lock().attach(agent.clipboard);
        self.audio.lock().attach(agent.audio);
        self.stream.lock().attach(agent.stream);
        self.attached.send_replace(true);
    }

    pub(crate) fn detach(&self) {
        self.input.lock().vacate();
        self.displays.lock().detach();
        self.system.lock().detach();
        self.clipboard.lock().detach();
        self.audio.lock().detach();
        self.stream.lock().detach();
    }

    pub(crate) async fn until_first_agent(&self) {
        self.attached
            .subscribe()
            .wait_for(|attached| *attached)
            .await
            .ok();
    }
}
