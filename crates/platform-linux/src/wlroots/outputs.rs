use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use openremote_media::{
    Arrangement, CallError, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink, Point, Size,
};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_manager_v1::ZwlrOutputManagerV1;

use super::actor::Actor;
use super::compositor::{Compositor, appeared};
use super::output_config::{HeadSetting, Management};
use crate::display_id::display_id;
use crate::error::LinuxError;

const WL_OUTPUT_VERSION: u32 = 4;
const APPEAR_POLLS: u32 = 100;
const APPEAR_POLL_INTERVAL: Duration = Duration::from_millis(20);

pub(crate) type SharedDisplays = Arc<Mutex<Vec<DisplayInfo>>>;
type VirtualNames = Arc<Mutex<Vec<String>>>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ModeFacts {
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) refresh: i32,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct OutputFacts {
    pub(crate) name: Option<String>,
    pub(crate) xdg_name: Option<String>,
    pub(crate) position: (i32, i32),
    pub(crate) transform: u32,
    pub(crate) mode: Option<ModeFacts>,
    pub(crate) scale: i32,
    pub(crate) logical_position: Option<(i32, i32)>,
    pub(crate) logical_size: Option<(i32, i32)>,
}

fn unsigned(value: i32) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

pub(crate) fn describe(facts: &OutputFacts) -> Option<DisplayInfo> {
    let name = facts.name.as_ref().or(facts.xdg_name.as_ref())?;
    let mode = facts.mode.filter(|mode| mode.width > 0 && mode.height > 0)?;
    let (width, height) = (unsigned(mode.width), unsigned(mode.height));
    let pixel_size = if facts.transform & 1 == 1 {
        Size::new(height, width)
    } else {
        Size::new(width, height)
    };
    let integer_scale = unsigned(facts.scale).max(1);
    let logical_size = facts
        .logical_size
        .map(|(w, h)| Size::new(unsigned(w), unsigned(h)))
        .filter(|size| size.w > 0 && size.h > 0)
        .unwrap_or(Size::new(
            (pixel_size.w / integer_scale).max(1),
            (pixel_size.h / integer_scale).max(1),
        ));
    let scale_milli = if facts.logical_size.is_some() {
        let milli =
            (u64::from(pixel_size.w) * 1000 + u64::from(logical_size.w) / 2) / u64::from(logical_size.w);
        u32::try_from(milli).unwrap_or(1000)
    } else {
        integer_scale * 1000
    };
    let (x, y) = facts.logical_position.unwrap_or(facts.position);
    Some(DisplayInfo {
        id: display_id(name),
        name: name.clone(),
        pixel_size,
        logical_size,
        scale_milli,
        refresh_millihz: unsigned(mode.refresh),
        origin: Point { x, y },
        is_primary: false,
        is_virtual: false,
    })
}

pub(crate) fn arrange(displays: &mut [DisplayInfo], virtual_names: &[String]) {
    displays.sort_by(|a, b| (a.origin.x, a.origin.y, &a.name).cmp(&(b.origin.x, b.origin.y, &b.name)));
    let primary = displays
        .iter()
        .position(|display| display.origin == Point::default())
        .unwrap_or(0);
    for (index, display) in displays.iter_mut().enumerate() {
        display.is_primary = index == primary;
        display.is_virtual = virtual_names.contains(&display.name);
    }
}

struct Entry {
    registry_name: u32,
    proxy: WlOutput,
    xdg: Option<ZxdgOutputV1>,
    facts: OutputFacts,
    announced: bool,
    xdg_seen: bool,
}

impl Entry {
    fn ready(&self) -> bool {
        self.announced && (self.xdg.is_none() || self.xdg_seen)
    }
}

pub(crate) struct OutputState {
    outputs: Vec<Entry>,
    xdg: Option<ZxdgOutputManagerV1>,
    pub(crate) management: Option<Management>,
    shared: SharedDisplays,
    virtual_names: VirtualNames,
    sink: Option<Box<dyn Fn(Vec<DisplayInfo>) + Send + Sync>>,
    announced: Vec<DisplayInfo>,
}

impl OutputState {
    fn add_output(&mut self, registry: &WlRegistry, queue: &QueueHandle<Self>, name: u32, version: u32) {
        let proxy = registry.bind::<WlOutput, _, _>(name, version.min(WL_OUTPUT_VERSION), queue, name);
        let xdg = self
            .xdg
            .as_ref()
            .map(|manager| manager.get_xdg_output(&proxy, queue, name));
        self.outputs.push(Entry {
            registry_name: name,
            proxy,
            xdg,
            facts: OutputFacts {
                scale: 1,
                ..OutputFacts::default()
            },
            announced: false,
            xdg_seen: false,
        });
    }

    fn remove_output(&mut self, name: u32) {
        if let Some(index) = self.outputs.iter().position(|entry| entry.registry_name == name) {
            let entry = self.outputs.remove(index);
            if entry.proxy.version() >= 3 {
                entry.proxy.release();
            }
        }
        self.refresh();
    }

    fn entry_mut(&mut self, registry_name: u32) -> Option<&mut Entry> {
        self.outputs
            .iter_mut()
            .find(|entry| entry.registry_name == registry_name)
    }

    fn refresh(&mut self) {
        let mut list: Vec<DisplayInfo> = self
            .outputs
            .iter()
            .filter(|entry| entry.ready())
            .filter_map(|entry| describe(&entry.facts))
            .collect();
        let virtual_names = self
            .virtual_names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        arrange(&mut list, &virtual_names);
        self.shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone_from(&list);
        if list != self.announced {
            self.announced.clone_from(&list);
            if let Some(sink) = &self.sink {
                sink(list);
            }
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for OutputState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == WlOutput::interface().name => state.add_output(registry, queue, name, version),
            wl_registry::Event::GlobalRemove { name } => state.remove_output(name),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for OutputState {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        registry_name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(entry) = state.entry_mut(*registry_name) else {
            return;
        };
        match event {
            wl_output::Event::Geometry { x, y, transform, .. } => {
                entry.facts.position = (x, y);
                entry.facts.transform = match transform {
                    WEnum::Value(known) => known.into(),
                    WEnum::Unknown(raw) => raw,
                };
            }
            wl_output::Event::Mode {
                flags,
                width,
                height,
                refresh,
            } => {
                if flags
                    .into_result()
                    .is_ok_and(|flags| flags.contains(wl_output::Mode::Current))
                {
                    entry.facts.mode = Some(ModeFacts {
                        width,
                        height,
                        refresh,
                    });
                }
            }
            wl_output::Event::Scale { factor } => entry.facts.scale = factor,
            wl_output::Event::Name { name } => entry.facts.name = Some(name),
            wl_output::Event::Done => {
                entry.announced = true;
                state.refresh();
            }
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for OutputState {
    fn event(
        state: &mut Self,
        _: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        registry_name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(entry) = state.entry_mut(*registry_name) else {
            return;
        };
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => {
                entry.facts.logical_position = Some((x, y));
                entry.xdg_seen = true;
            }
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                entry.facts.logical_size = Some((width, height));
                entry.xdg_seen = true;
            }
            zxdg_output_v1::Event::Name { name } => entry.facts.xdg_name = Some(name),
            zxdg_output_v1::Event::Done => state.refresh(),
            _ => {}
        }
    }
}

delegate_noop!(OutputState: ZxdgOutputManagerV1);

fn setup(
    connection: &Connection,
    shared: SharedDisplays,
    virtual_names: VirtualNames,
) -> Result<(wayland_client::EventQueue<OutputState>, OutputState), LinuxError> {
    let (globals, mut queue) = registry_queue_init::<OutputState>(connection)
        .map_err(|error| LinuxError::failed("the wayland registry", error))?;
    let handle = queue.handle();
    let mut state = OutputState {
        outputs: Vec::new(),
        xdg: globals.bind(&handle, 1..=3, ()).ok(),
        management: globals
            .bind::<ZwlrOutputManagerV1, _, _>(&handle, 1..=4, ())
            .ok()
            .map(Management::new),
        shared,
        virtual_names,
        sink: None,
        announced: Vec::new(),
    };
    for global in globals.contents().clone_list() {
        if global.interface == WlOutput::interface().name {
            state.add_output(globals.registry(), &handle, global.name, global.version);
        }
    }
    for _ in 0..2 {
        queue
            .roundtrip(&mut state)
            .map_err(|error| LinuxError::failed("listing outputs", error))?;
    }
    Ok((queue, state))
}

pub(crate) struct WaylandOutputs {
    pub(super) actor: Actor<OutputState>,
    shared: SharedDisplays,
}

impl WaylandOutputs {
    pub(crate) fn open() -> Result<Self, LinuxError> {
        Self::open_marking(VirtualNames::default())
    }

    fn open_marking(virtual_names: VirtualNames) -> Result<Self, LinuxError> {
        let shared = SharedDisplays::default();
        let actor = Actor::spawn("openremote-wl-outputs", super::connect()?, {
            let shared = Arc::clone(&shared);
            move |connection| setup(connection, shared, virtual_names)
        })?;
        Ok(Self { actor, shared })
    }

    pub(crate) fn current(&self) -> Vec<DisplayInfo> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn watch(&self, changed: Box<dyn Fn(Vec<DisplayInfo>) + Send + Sync>) {
        if let Err(error) = self.actor.call(move |state, _| state.sink = Some(changed)) {
            tracing::warn!(%error, "watching displays failed");
        }
    }

    pub(super) fn shared(&self) -> SharedDisplays {
        Arc::clone(&self.shared)
    }
}

pub(crate) struct WlrootsDisplays {
    outputs: WaylandOutputs,
    virtual_names: VirtualNames,
    compositor: Option<Compositor>,
}

impl WlrootsDisplays {
    pub(crate) fn open() -> Result<Self, LinuxError> {
        let virtual_names = VirtualNames::default();
        Ok(Self {
            outputs: WaylandOutputs::open_marking(Arc::clone(&virtual_names))?,
            virtual_names,
            compositor: Compositor::from_env(),
        })
    }

    pub(crate) fn shared(&self) -> SharedDisplays {
        self.outputs.shared()
    }

    fn current(&self) -> Vec<DisplayInfo> {
        self.outputs.current()
    }

    fn name_of(&self, id: u32) -> Option<String> {
        self.current()
            .into_iter()
            .find(|display| display.id == id)
            .map(|display| display.name)
    }

    fn wait_for(&self, id: u32, size: Size) -> Result<(), CallError> {
        for _ in 0..APPEAR_POLLS {
            if self
                .current()
                .iter()
                .any(|display| display.id == id && display.pixel_size == size)
            {
                return Ok(());
            }
            std::thread::sleep(APPEAR_POLL_INTERVAL);
        }
        Err(CallError::TimedOut)
    }

    fn virtual_name(&self, id: u32) -> Option<String> {
        let name = self.name_of(id)?;
        self.virtual_names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&name)
            .then_some(name)
    }
}

impl DisplayBackend for WlrootsDisplays {
    fn displays(&self) -> Vec<DisplayInfo> {
        self.current()
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        self.outputs
            .watch(Box::new(move |displays| sink.changed(displays)));
    }

    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        let name = self.name_of(id).ok_or(CallError::NotFound)?;
        self.outputs
            .actor
            .request(move |state, queue, reply| match state.management.as_mut() {
                None => reply.send(Err(CallError::Unsupported)),
                Some(management) => match management.retarget(&name, mode) {
                    Some(wanted) => management.apply(queue, &[wanted], reply),
                    None => reply.send(Err(CallError::NotFound)),
                },
            })?
    }

    fn create_virtual(&mut self, mode: DisplayMode) -> Result<u32, CallError> {
        let compositor = self.compositor.as_ref().ok_or(CallError::Unsupported)?;
        let before = compositor.outputs()?;
        compositor.create_headless()?;
        let name = appeared(&before, &compositor.outputs()?)
            .ok_or_else(|| CallError::Failed("the compositor created no output".to_owned()))?;
        self.virtual_names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(name.clone());
        if let Err(error) = compositor.set_mode(&name, mode) {
            self.destroy_virtual(display_id(&name));
            return Err(error.into());
        }
        let id = display_id(&name);
        self.wait_for(id, mode.pixel_size)?;
        Ok(id)
    }

    fn resize_virtual(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        let compositor = self.compositor.as_ref().ok_or(CallError::Unsupported)?;
        let name = self.virtual_name(id).ok_or(CallError::NotFound)?;
        compositor.set_mode(&name, mode)?;
        self.wait_for(id, mode.pixel_size)
    }

    fn destroy_virtual(&mut self, id: u32) {
        let Some(compositor) = self.compositor.as_ref() else {
            return;
        };
        let known = {
            let names = self.virtual_names.lock().unwrap_or_else(PoisonError::into_inner);
            names.iter().find(|name| display_id(name) == id).cloned()
        };
        let Some(name) = known else {
            return;
        };
        if let Err(error) = compositor.remove(&name) {
            tracing::warn!(%error, "removing the virtual output failed");
            return;
        }
        self.virtual_names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|existing| *existing != name);
    }

    fn snapshot(&self) -> Arrangement {
        let settings = self
            .outputs
            .actor
            .call(|state, _| state.management.as_ref().map(Management::settings))
            .ok()
            .flatten();
        settings
            .and_then(|settings| serde_json::to_vec(&settings).ok())
            .map_or_else(Arrangement::default, |bytes| Arrangement(bytes.into()))
    }

    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError> {
        if arrangement.0.is_empty() {
            return Ok(());
        }
        let wanted: Vec<HeadSetting> = serde_json::from_slice(&arrangement.0)
            .map_err(|error| CallError::Failed(format!("the saved output layout is unreadable: {error}")))?;
        self.outputs
            .actor
            .request(move |state, queue, reply| match state.management.as_mut() {
                None => reply.send(Err(CallError::Unsupported)),
                Some(management) => management.apply(queue, &wanted, reply),
            })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(name: &str) -> OutputFacts {
        OutputFacts {
            name: Some(name.to_owned()),
            scale: 1,
            mode: Some(ModeFacts {
                width: 3840,
                height: 2160,
                refresh: 59_997,
            }),
            ..OutputFacts::default()
        }
    }

    #[test]
    fn an_output_becomes_a_display_with_its_connector_id() {
        let info = describe(&facts("HDMI-A-1")).expect("the output is complete");
        assert_eq!(info.id, display_id("HDMI-A-1"));
        assert_eq!(info.pixel_size, Size::new(3840, 2160));
        assert_eq!(info.logical_size, Size::new(3840, 2160));
        assert_eq!((info.scale_milli, info.refresh_millihz), (1000, 59_997));
        assert!(!info.is_virtual);
    }

    #[test]
    fn the_logical_size_from_xdg_output_gives_the_fractional_scale_and_position() {
        let output = OutputFacts {
            logical_size: Some((2560, 1440)),
            logical_position: Some((-2560, 40)),
            position: (9, 9),
            ..facts("DP-1")
        };
        let info = describe(&output).expect("the output is complete");
        assert_eq!(info.logical_size, Size::new(2560, 1440));
        assert_eq!(info.scale_milli, 1500);
        assert_eq!(info.origin, Point { x: -2560, y: 40 });
    }

    #[test]
    fn without_xdg_output_the_integer_scale_and_geometry_position_are_used() {
        let output = OutputFacts {
            scale: 2,
            position: (1920, 0),
            ..facts("eDP-1")
        };
        let info = describe(&output).expect("the output is complete");
        assert_eq!(info.logical_size, Size::new(1920, 1080));
        assert_eq!(info.scale_milli, 2000);
        assert_eq!(info.origin, Point { x: 1920, y: 0 });
    }

    #[test]
    fn a_rotated_output_swaps_its_pixel_axes() {
        let output = OutputFacts {
            transform: 1,
            ..facts("DP-2")
        };
        assert_eq!(
            describe(&output).map(|info| info.pixel_size),
            Some(Size::new(2160, 3840))
        );
    }

    #[test]
    fn the_xdg_name_stands_in_for_a_missing_wl_output_name() {
        let output = OutputFacts {
            name: None,
            xdg_name: Some("DP-3".to_owned()),
            ..facts("unused")
        };
        assert_eq!(describe(&output).map(|info| info.id), Some(display_id("DP-3")));
    }

    #[test]
    fn an_output_without_a_name_or_a_current_mode_is_not_listed() {
        assert!(
            describe(&OutputFacts {
                name: None,
                ..facts("x")
            })
            .is_none()
        );
        assert!(
            describe(&OutputFacts {
                mode: None,
                ..facts("x")
            })
            .is_none()
        );
    }

    #[test]
    fn displays_are_ordered_by_position_and_the_one_at_the_origin_is_primary() {
        let mut displays: Vec<DisplayInfo> = [("DP-1", -1920), ("HDMI-A-1", 0), ("DP-2", 2560)]
            .into_iter()
            .map(|(name, x)| {
                describe(&OutputFacts {
                    logical_position: Some((x, 0)),
                    logical_size: Some((1920, 1080)),
                    ..facts(name)
                })
                .expect("the output is complete")
            })
            .collect();
        displays.reverse();
        arrange(&mut displays, &["DP-2".to_owned()]);
        let order: Vec<(&str, bool, bool)> = displays
            .iter()
            .map(|display| (display.name.as_str(), display.is_primary, display.is_virtual))
            .collect();
        assert_eq!(
            order,
            vec![
                ("DP-1", false, false),
                ("HDMI-A-1", true, false),
                ("DP-2", false, true)
            ]
        );
    }

    #[test]
    fn without_an_output_at_the_origin_the_first_one_is_primary() {
        let mut displays: Vec<DisplayInfo> = [("DP-1", 100), ("DP-2", 2000)]
            .into_iter()
            .map(|(name, x)| {
                describe(&OutputFacts {
                    logical_position: Some((x, 5)),
                    ..facts(name)
                })
                .expect("the output is complete")
            })
            .collect();
        arrange(&mut displays, &[]);
        assert!(displays[0].is_primary && !displays[1].is_primary);
    }
}
