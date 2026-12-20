use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::pipe::{PipeFlags, pipe_with};
use rustix::time::Timespec;
use wayland_client::backend::ObjectId;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_device_v1::{
    self, ExtDataControlDeviceV1,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::ExtDataControlManagerV1;
use wayland_protocols::ext::data_control::v1::client::ext_data_control_offer_v1::{
    self, ExtDataControlOfferV1,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_source_v1::{
    self, ExtDataControlSourceV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_device_v1::{
    self, ZwlrDataControlDeviceV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_manager_v1::ZwlrDataControlManagerV1;
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_offer_v1::{
    self, ZwlrDataControlOfferV1,
};
use wayland_protocols_wlr::data_control::v1::client::zwlr_data_control_source_v1::{
    self, ZwlrDataControlSourceV1,
};

use super::actor::Actor;
use crate::error::LinuxError;
use crate::mime::{decode, encode, format_for_mime, formats_of, is_own_selection, mimes_to_offer, pick_mime};

const READ_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CLIPBOARD_BYTES: usize = 256 << 20;
const READ_CHUNK: usize = 64 << 10;

enum Source {
    Ext(ExtDataControlSourceV1),
    Wlr(ZwlrDataControlSourceV1),
}

impl Source {
    fn id(&self) -> ObjectId {
        match self {
            Self::Ext(source) => source.id(),
            Self::Wlr(source) => source.id(),
        }
    }

    fn destroy(&self) {
        match self {
            Self::Ext(source) => source.destroy(),
            Self::Wlr(source) => source.destroy(),
        }
    }
}

enum Offer {
    Ext(ExtDataControlOfferV1),
    Wlr(ZwlrDataControlOfferV1),
}

impl Offer {
    fn id(&self) -> ObjectId {
        match self {
            Self::Ext(offer) => offer.id(),
            Self::Wlr(offer) => offer.id(),
        }
    }

    fn receive(&self, mime: &str, fd: BorrowedFd<'_>) {
        match self {
            Self::Ext(offer) => offer.receive(mime.to_owned(), fd),
            Self::Wlr(offer) => offer.receive(mime.to_owned(), fd),
        }
    }

    fn destroy(&self) {
        match self {
            Self::Ext(offer) => offer.destroy(),
            Self::Wlr(offer) => offer.destroy(),
        }
    }
}

enum Control {
    Ext {
        manager: ExtDataControlManagerV1,
        device: ExtDataControlDeviceV1,
    },
    Wlr {
        manager: ZwlrDataControlManagerV1,
        device: ZwlrDataControlDeviceV1,
    },
}

impl Control {
    fn publish(&self, queue: &QueueHandle<ClipboardState>, mimes: &[&str]) -> Source {
        match self {
            Self::Ext { manager, device } => {
                let source = manager.create_data_source(queue, ());
                for mime in mimes {
                    source.offer((*mime).to_owned());
                }
                device.set_selection(Some(&source));
                Source::Ext(source)
            }
            Self::Wlr { manager, device } => {
                let source = manager.create_data_source(queue, ());
                for mime in mimes {
                    source.offer((*mime).to_owned());
                }
                device.set_selection(Some(&source));
                Source::Wlr(source)
            }
        }
    }
}

struct Introduced {
    offer: Offer,
    mimes: Vec<String>,
}

struct Published {
    source: Source,
    mimes: Vec<String>,
    provider: Arc<dyn ClipboardProvider>,
}

pub(crate) struct ClipboardState {
    control: Control,
    introduced: HashMap<ObjectId, Introduced>,
    current: Option<Introduced>,
    published: Option<Published>,
    sink: Option<Box<dyn ClipboardSink>>,
}

impl ClipboardState {
    fn introduce(&mut self, offer: Offer) {
        self.introduced.insert(
            offer.id(),
            Introduced {
                offer,
                mimes: Vec::new(),
            },
        );
    }

    fn add_mime(&mut self, offer: &ObjectId, mime: String) {
        if let Some(introduced) = self.introduced.get_mut(offer) {
            introduced.mimes.push(mime);
        }
    }

    fn select(&mut self, offer: Option<ObjectId>) {
        if let Some(previous) = self.current.take() {
            previous.offer.destroy();
        }
        let Some(introduced) = offer.and_then(|id| self.introduced.remove(&id)) else {
            return;
        };
        let formats = formats_of(&introduced.mimes);
        let ours = self
            .published
            .as_ref()
            .is_some_and(|published| is_own_selection(&published.mimes, &introduced.mimes));
        self.current = Some(introduced);
        if ours || formats.is_empty() {
            return;
        }
        if let Some(sink) = &self.sink {
            sink.changed(formats);
        }
    }

    fn drop_primary(&mut self, offer: Option<ObjectId>) {
        if let Some(introduced) = offer.and_then(|id| self.introduced.remove(&id)) {
            introduced.offer.destroy();
        }
    }

    fn serve(&self, source: &ObjectId, mime: &str, fd: OwnedFd) {
        let Some(published) = self
            .published
            .as_ref()
            .filter(|published| published.source.id() == *source)
        else {
            return;
        };
        let Some(format) = format_for_mime(mime) else {
            return;
        };
        let provider = Arc::clone(&published.provider);
        let spawned = std::thread::Builder::new()
            .name("openremote-clipboard-send".to_owned())
            .spawn(move || deliver(provider.as_ref(), format, fd));
        if let Err(error) = spawned {
            tracing::warn!(%error, "starting the clipboard sender failed");
        }
    }

    fn cancelled(&mut self, source: &ObjectId) {
        let ours = self
            .published
            .as_ref()
            .is_some_and(|published| published.source.id() == *source);
        if let Some(published) = self.published.take_if(|_| ours) {
            published.source.destroy();
        }
    }

    fn publish(
        &mut self,
        queue: &QueueHandle<Self>,
        formats: &[ClipboardFormat],
        provider: Arc<dyn ClipboardProvider>,
    ) {
        let mimes = mimes_to_offer(formats);
        let source = self.control.publish(queue, &mimes);
        let previous = self.published.replace(Published {
            source,
            mimes: mimes.into_iter().map(str::to_owned).collect(),
            provider,
        });
        if let Some(previous) = previous {
            previous.source.destroy();
        }
    }

    fn start_receive(&self, format: ClipboardFormat) -> Result<OwnedFd, CallError> {
        let current = self.current.as_ref().ok_or(CallError::NotFound)?;
        let mime = pick_mime(format, &current.mimes).ok_or(CallError::NotFound)?;
        let (reader, writer) = pipe_with(PipeFlags::CLOEXEC)
            .map_err(|error| CallError::Failed(format!("opening a pipe failed: {error}")))?;
        current.offer.receive(mime, writer.as_fd());
        Ok(reader)
    }
}

fn deliver(provider: &dyn ClipboardProvider, format: ClipboardFormat, fd: OwnedFd) {
    match provider.provide(format) {
        Ok(data) => {
            if let Err(error) = File::from(fd).write_all(&encode(&data)) {
                tracing::debug!(%error, "the clipboard reader went away");
            }
        }
        Err(error) => tracing::warn!(%error, "providing clipboard data failed"),
    }
}

fn read_all(reader: &OwnedFd) -> Result<Vec<u8>, CallError> {
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut data = Vec::new();
    let mut chunk = vec![0u8; READ_CHUNK];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(CallError::TimedOut);
        }
        let timeout = Timespec {
            tv_sec: i64::try_from(remaining.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: i64::from(remaining.subsec_nanos()),
        };
        let mut fds = [PollFd::new(reader, PollFlags::IN)];
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Ok(_) => {}
            Err(error) => {
                return Err(CallError::Failed(format!(
                    "waiting for clipboard data failed: {error}"
                )));
            }
        }
        match rustix::io::read(reader, &mut chunk) {
            Ok(0) => return Ok(data),
            Ok(count) => {
                data.extend_from_slice(&chunk[..count]);
                if data.len() > MAX_CLIPBOARD_BYTES {
                    return Err(CallError::Failed("the clipboard content is too large".to_owned()));
                }
            }
            Err(rustix::io::Errno::INTR | rustix::io::Errno::AGAIN) => {}
            Err(error) => {
                return Err(CallError::Failed(format!(
                    "reading clipboard data failed: {error}"
                )));
            }
        }
    }
}

struct ReadyItems(Vec<ClipboardData>);

impl ClipboardProvider for ReadyItems {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.0
            .iter()
            .find(|item| item.format() == format)
            .cloned()
            .ok_or(CallError::NotFound)
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for ClipboardState {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(ClipboardState: ignore WlSeat);
delegate_noop!(ClipboardState: ExtDataControlManagerV1);
delegate_noop!(ClipboardState: ZwlrDataControlManagerV1);

macro_rules! data_control_dispatch {
    ($device_mod:ident, $device:ty, $offer_mod:ident, $offer:ty, $source_mod:ident, $source:ty, $variant:ident) => {
        impl Dispatch<$device, ()> for ClipboardState {
            fn event(
                state: &mut Self,
                _: &$device,
                event: $device_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $device_mod::Event::DataOffer { id } => state.introduce(Offer::$variant(id)),
                    $device_mod::Event::Selection { id } => state.select(id.map(|offer| offer.id())),
                    $device_mod::Event::PrimarySelection { id } => state.drop_primary(id.map(|offer| offer.id())),
                    _ => {}
                }
            }

            event_created_child!(ClipboardState, $device, [
                $device_mod::EVT_DATA_OFFER_OPCODE => ($offer, ()),
            ]);
        }

        impl Dispatch<$offer, ()> for ClipboardState {
            fn event(
                state: &mut Self,
                offer: &$offer,
                event: $offer_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                if let $offer_mod::Event::Offer { mime_type } = event {
                    state.add_mime(&offer.id(), mime_type);
                }
            }
        }

        impl Dispatch<$source, ()> for ClipboardState {
            fn event(
                state: &mut Self,
                source: &$source,
                event: $source_mod::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
                match event {
                    $source_mod::Event::Send { mime_type, fd } => state.serve(&source.id(), &mime_type, fd),
                    $source_mod::Event::Cancelled => state.cancelled(&source.id()),
                    _ => {}
                }
            }
        }
    };
}

data_control_dispatch!(
    ext_data_control_device_v1,
    ExtDataControlDeviceV1,
    ext_data_control_offer_v1,
    ExtDataControlOfferV1,
    ext_data_control_source_v1,
    ExtDataControlSourceV1,
    Ext
);
data_control_dispatch!(
    zwlr_data_control_device_v1,
    ZwlrDataControlDeviceV1,
    zwlr_data_control_offer_v1,
    ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1,
    ZwlrDataControlSourceV1,
    Wlr
);

fn setup(connection: &Connection) -> Result<(EventQueue<ClipboardState>, ClipboardState), LinuxError> {
    let (globals, mut queue) = registry_queue_init::<ClipboardState>(connection)
        .map_err(|error| LinuxError::failed("the wayland registry", error))?;
    let handle = queue.handle();
    let seat: WlSeat = globals
        .bind(&handle, 1..=1, ())
        .map_err(|_| LinuxError::Unavailable("a wayland seat"))?;
    let control = if let Ok(manager) = globals.bind::<ExtDataControlManagerV1, _, _>(&handle, 1..=1, ()) {
        Control::Ext {
            device: manager.get_data_device(&seat, &handle, ()),
            manager,
        }
    } else if let Ok(manager) = globals.bind::<ZwlrDataControlManagerV1, _, _>(&handle, 1..=2, ()) {
        Control::Wlr {
            device: manager.get_data_device(&seat, &handle, ()),
            manager,
        }
    } else {
        return Err(LinuxError::Unavailable("the data control protocol"));
    };
    let mut state = ClipboardState {
        control,
        introduced: HashMap::new(),
        current: None,
        published: None,
        sink: None,
    };
    queue
        .roundtrip(&mut state)
        .map_err(|error| LinuxError::failed("reading the clipboard", error))?;
    Ok((queue, state))
}

pub(crate) struct WlrootsClipboard {
    actor: Actor<ClipboardState>,
}

impl WlrootsClipboard {
    pub(crate) fn open() -> Result<Self, LinuxError> {
        Ok(Self {
            actor: Actor::spawn("openremote-wl-clipboard", super::connect()?, setup)?,
        })
    }

    fn publish(
        &mut self,
        formats: Vec<ClipboardFormat>,
        provider: Arc<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        self.actor
            .call(move |state, queue| state.publish(queue, &formats, provider))
    }
}

impl ClipboardBackend for WlrootsClipboard {
    fn watch(&mut self, sink: Box<dyn ClipboardSink>) -> Result<(), CallError> {
        self.actor.call(move |state, _| state.sink = Some(sink))
    }

    fn unwatch(&mut self) {
        if let Err(error) = self.actor.call(|state, _| state.sink = None) {
            tracing::warn!(%error, "stopping the clipboard watch failed");
        }
    }

    fn read(&mut self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        let reader = self.actor.call(move |state, _| state.start_receive(format))??;
        decode(format, read_all(&reader)?)
    }

    fn promise(
        &mut self,
        formats: &[ClipboardFormat],
        provider: Box<dyn ClipboardProvider>,
    ) -> Result<(), CallError> {
        self.publish(formats.to_vec(), Arc::from(provider))
    }

    fn write(&mut self, items: &[ClipboardData]) -> Result<(), CallError> {
        let formats = items.iter().map(ClipboardData::format).collect();
        self.publish(formats, Arc::new(ReadyItems(items.to_vec())))
    }
}
