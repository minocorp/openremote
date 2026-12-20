use openremote_media::{CallError, DisplayMode};
use serde::{Deserialize, Serialize};
use wayland_client::protocol::wl_output::Transform;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1;
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_v1::{
    self, ZwlrOutputConfigurationV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_head_v1::{self, ZwlrOutputHeadV1};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_manager_v1::{
    self, ZwlrOutputManagerV1,
};
use wayland_protocols_wlr::output_management::v1::client::zwlr_output_mode_v1::{self, ZwlrOutputModeV1};

use super::actor::Reply;
use super::outputs::OutputState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ModeSetting {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) refresh_millihz: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct HeadSetting {
    pub(crate) name: String,
    pub(crate) enabled: bool,
    pub(crate) mode: Option<ModeSetting>,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) transform: u32,
    pub(crate) scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModeChoice {
    Listed(usize),
    Custom(ModeSetting),
}

pub(crate) fn closest_mode(modes: &[ModeSetting], want: DisplayMode) -> Option<ModeSetting> {
    modes.iter().copied().min_by_key(|mode| {
        let size_gap = u64::from(mode.width.abs_diff(want.pixel_size.w))
            + u64::from(mode.height.abs_diff(want.pixel_size.h));
        let refresh_gap = if want.refresh_millihz == 0 {
            0
        } else {
            mode.refresh_millihz.abs_diff(want.refresh_millihz)
        };
        (size_gap, refresh_gap, std::cmp::Reverse(mode.refresh_millihz))
    })
}

pub(crate) fn retarget(head: &HeadSetting, modes: &[ModeSetting], want: DisplayMode) -> Option<HeadSetting> {
    let mode = closest_mode(modes, want)?;
    Some(HeadSetting {
        mode: Some(mode),
        scale: if want.scale_milli == 0 {
            head.scale
        } else {
            f64::from(want.scale_milli) / 1000.0
        },
        ..head.clone()
    })
}

pub(crate) fn merge_settings(current: &[HeadSetting], wanted: &[HeadSetting]) -> Vec<HeadSetting> {
    current
        .iter()
        .map(|head| {
            wanted
                .iter()
                .find(|setting| setting.name == head.name)
                .unwrap_or(head)
                .clone()
        })
        .collect()
}

pub(crate) fn choose_mode(listed: &[ModeSetting], wanted: ModeSetting) -> ModeChoice {
    let same_size = |mode: &ModeSetting| mode.width == wanted.width && mode.height == wanted.height;
    listed
        .iter()
        .position(|mode| *mode == wanted)
        .or_else(|| {
            listed
                .iter()
                .enumerate()
                .filter(|(_, mode)| same_size(mode))
                .min_by_key(|(_, mode)| mode.refresh_millihz.abs_diff(wanted.refresh_millihz))
                .map(|(index, _)| index)
        })
        .map_or(ModeChoice::Custom(wanted), ModeChoice::Listed)
}

struct Mode {
    proxy: ZwlrOutputModeV1,
    setting: ModeSetting,
}

struct Head {
    proxy: ZwlrOutputHeadV1,
    name: String,
    enabled: bool,
    x: i32,
    y: i32,
    transform: u32,
    scale: f64,
    modes: Vec<Mode>,
    current: Option<ZwlrOutputModeV1>,
}

impl Head {
    fn new(proxy: ZwlrOutputHeadV1) -> Self {
        Self {
            proxy,
            name: String::new(),
            enabled: false,
            x: 0,
            y: 0,
            transform: 0,
            scale: 1.0,
            modes: Vec::new(),
            current: None,
        }
    }

    fn listed_modes(&self) -> Vec<ModeSetting> {
        self.modes.iter().map(|mode| mode.setting).collect()
    }

    fn setting(&self) -> HeadSetting {
        HeadSetting {
            name: self.name.clone(),
            enabled: self.enabled,
            mode: self
                .current
                .as_ref()
                .and_then(|current| self.modes.iter().find(|mode| mode.proxy == *current))
                .map(|mode| mode.setting),
            x: self.x,
            y: self.y,
            transform: self.transform,
            scale: self.scale,
        }
    }

    fn configure(&self, target: &ZwlrOutputConfigurationHeadV1, setting: &HeadSetting) {
        if let Some(wanted) = setting.mode {
            match choose_mode(&self.listed_modes(), wanted) {
                ModeChoice::Listed(index) => target.set_mode(&self.modes[index].proxy),
                ModeChoice::Custom(mode) => target.set_custom_mode(
                    i32::try_from(mode.width).unwrap_or(i32::MAX),
                    i32::try_from(mode.height).unwrap_or(i32::MAX),
                    i32::try_from(mode.refresh_millihz).unwrap_or(0),
                ),
            }
        }
        target.set_position(setting.x, setting.y);
        if let Ok(transform) = Transform::try_from(setting.transform) {
            target.set_transform(transform);
        }
        target.set_scale(setting.scale);
    }
}

struct Pending {
    configuration: ZwlrOutputConfigurationV1,
    reply: Reply<Result<(), CallError>>,
}

pub(crate) struct Management {
    manager: ZwlrOutputManagerV1,
    serial: u32,
    heads: Vec<Head>,
    pending: Option<Pending>,
}

impl Management {
    pub(crate) fn new(manager: ZwlrOutputManagerV1) -> Self {
        Self {
            manager,
            serial: 0,
            heads: Vec::new(),
            pending: None,
        }
    }

    pub(crate) fn settings(&self) -> Vec<HeadSetting> {
        self.heads.iter().map(Head::setting).collect()
    }

    pub(crate) fn retarget(&self, name: &str, want: DisplayMode) -> Option<HeadSetting> {
        let head = self.heads.iter().find(|head| head.name == name)?;
        retarget(&head.setting(), &head.listed_modes(), want)
    }

    pub(crate) fn apply(
        &mut self,
        queue: &QueueHandle<OutputState>,
        wanted: &[HeadSetting],
        reply: Reply<Result<(), CallError>>,
    ) {
        let settings = merge_settings(&self.settings(), wanted);
        let configuration = self.manager.create_configuration(self.serial, queue, ());
        for setting in &settings {
            let Some(head) = self.heads.iter().find(|head| head.name == setting.name) else {
                continue;
            };
            if setting.enabled {
                let target = configuration.enable_head(&head.proxy, queue, ());
                head.configure(&target, setting);
            } else {
                configuration.disable_head(&head.proxy);
            }
        }
        configuration.apply();
        let superseded = self.pending.replace(Pending { configuration, reply });
        if let Some(superseded) = superseded {
            superseded.configuration.destroy();
            superseded.reply.send(Err(CallError::Failed(
                "another output layout change replaced this one".to_owned(),
            )));
        }
    }

    fn finish(&mut self, result: Result<(), CallError>) {
        if let Some(pending) = self.pending.take() {
            pending.configuration.destroy();
            pending.reply.send(result);
        }
    }

    fn head_mut(&mut self, proxy: &ZwlrOutputHeadV1) -> Option<&mut Head> {
        self.heads.iter_mut().find(|head| head.proxy == *proxy)
    }

    fn mode_mut(&mut self, proxy: &ZwlrOutputModeV1) -> Option<&mut Mode> {
        self.heads
            .iter_mut()
            .flat_map(|head| head.modes.iter_mut())
            .find(|mode| mode.proxy == *proxy)
    }
}

fn raw_transform(transform: WEnum<Transform>) -> u32 {
    match transform {
        WEnum::Value(known) => known.into(),
        WEnum::Unknown(raw) => raw,
    }
}

fn positive(value: i32) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

impl Dispatch<ZwlrOutputManagerV1, ()> for OutputState {
    fn event(
        state: &mut Self,
        _: &ZwlrOutputManagerV1,
        event: zwlr_output_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_output_manager_v1::Event::Head { head } => {
                if let Some(management) = state.management.as_mut() {
                    management.heads.push(Head::new(head));
                }
            }
            zwlr_output_manager_v1::Event::Done { serial } => {
                if let Some(management) = state.management.as_mut() {
                    management.serial = serial;
                }
            }
            zwlr_output_manager_v1::Event::Finished => state.management = None,
            _ => {}
        }
    }

    event_created_child!(OutputState, ZwlrOutputManagerV1, [
        zwlr_output_manager_v1::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for OutputState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrOutputHeadV1,
        event: zwlr_output_head_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(management) = state.management.as_mut() else {
            return;
        };
        if let zwlr_output_head_v1::Event::Finished = event {
            management.heads.retain(|head| head.proxy != *proxy);
            return;
        }
        let Some(head) = management.head_mut(proxy) else {
            return;
        };
        match event {
            zwlr_output_head_v1::Event::Name { name } => head.name = name,
            zwlr_output_head_v1::Event::Enabled { enabled } => head.enabled = enabled != 0,
            zwlr_output_head_v1::Event::Position { x, y } => (head.x, head.y) = (x, y),
            zwlr_output_head_v1::Event::Transform { transform } => head.transform = raw_transform(transform),
            zwlr_output_head_v1::Event::Scale { scale } => head.scale = scale,
            zwlr_output_head_v1::Event::Mode { mode } => head.modes.push(Mode {
                proxy: mode,
                setting: ModeSetting {
                    width: 0,
                    height: 0,
                    refresh_millihz: 0,
                },
            }),
            zwlr_output_head_v1::Event::CurrentMode { mode } => head.current = Some(mode),
            _ => {}
        }
    }

    event_created_child!(OutputState, ZwlrOutputHeadV1, [
        zwlr_output_head_v1::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for OutputState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrOutputModeV1,
        event: zwlr_output_mode_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(management) = state.management.as_mut() else {
            return;
        };
        match event {
            zwlr_output_mode_v1::Event::Size { width, height } => {
                if let Some(mode) = management.mode_mut(proxy) {
                    mode.setting.width = positive(width);
                    mode.setting.height = positive(height);
                }
            }
            zwlr_output_mode_v1::Event::Refresh { refresh } => {
                if let Some(mode) = management.mode_mut(proxy) {
                    mode.setting.refresh_millihz = positive(refresh);
                }
            }
            zwlr_output_mode_v1::Event::Finished => {
                for head in &mut management.heads {
                    head.modes.retain(|mode| mode.proxy != *proxy);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for OutputState {
    fn event(
        state: &mut Self,
        _: &ZwlrOutputConfigurationV1,
        event: zwlr_output_configuration_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(management) = state.management.as_mut() else {
            return;
        };
        match event {
            zwlr_output_configuration_v1::Event::Succeeded => management.finish(Ok(())),
            zwlr_output_configuration_v1::Event::Failed => management.finish(Err(CallError::Failed(
                "the compositor rejected the output layout".to_owned(),
            ))),
            zwlr_output_configuration_v1::Event::Cancelled => management.finish(Err(CallError::Failed(
                "the output layout changed while it was being applied".to_owned(),
            ))),
            _ => {}
        }
    }
}

delegate_noop!(OutputState: ZwlrOutputConfigurationHeadV1);

#[cfg(test)]
mod tests {
    use openremote_media::Size;

    use super::*;

    const fn mode(width: u32, height: u32, hertz: u32) -> ModeSetting {
        ModeSetting {
            width,
            height,
            refresh_millihz: hertz * 1000,
        }
    }

    const fn want(width: u32, height: u32, hertz: u32) -> DisplayMode {
        DisplayMode {
            pixel_size: Size::new(width, height),
            scale_milli: 0,
            refresh_millihz: hertz * 1000,
        }
    }

    fn head(name: &str, x: i32, current: ModeSetting) -> HeadSetting {
        HeadSetting {
            name: name.to_owned(),
            enabled: true,
            mode: Some(current),
            x,
            y: 0,
            transform: 0,
            scale: 1.0,
        }
    }

    #[test]
    fn the_exact_mode_is_taken_when_the_display_lists_it() {
        let modes = [mode(1920, 1080, 60), mode(2560, 1440, 60), mode(2560, 1440, 144)];
        assert_eq!(
            closest_mode(&modes, want(2560, 1440, 144)),
            Some(mode(2560, 1440, 144))
        );
    }

    #[test]
    fn the_closest_size_wins_and_then_the_closest_refresh() {
        let modes = [mode(1920, 1080, 60), mode(2560, 1440, 60), mode(2560, 1440, 144)];
        assert_eq!(
            closest_mode(&modes, want(2400, 1350, 120)),
            Some(mode(2560, 1440, 144))
        );
        assert_eq!(
            closest_mode(&modes, want(1280, 720, 60)),
            Some(mode(1920, 1080, 60))
        );
    }

    #[test]
    fn without_a_requested_refresh_the_fastest_mode_of_that_size_wins() {
        let modes = [mode(2560, 1440, 60), mode(2560, 1440, 144), mode(2560, 1440, 30)];
        assert_eq!(
            closest_mode(&modes, want(2560, 1440, 0)),
            Some(mode(2560, 1440, 144))
        );
    }

    #[test]
    fn a_display_without_modes_has_no_closest_mode() {
        assert_eq!(closest_mode(&[], want(1920, 1080, 60)), None);
    }

    #[test]
    fn retargeting_changes_the_mode_and_scale_but_keeps_the_position() {
        let current = head("DP-1", 1920, mode(1920, 1080, 60));
        let modes = [mode(1920, 1080, 60), mode(3840, 2160, 60)];
        let wanted = DisplayMode {
            scale_milli: 1500,
            ..want(3840, 2160, 60)
        };
        let result = retarget(&current, &modes, wanted).expect("a mode is listed");
        assert_eq!(result.mode, Some(mode(3840, 2160, 60)));
        assert_eq!((result.x, result.scale), (1920, 1.5));
        let unscaled = retarget(&current, &modes, want(3840, 2160, 60)).expect("a mode is listed");
        assert_eq!(unscaled.scale, 1.0);
    }

    #[test]
    fn a_configuration_keeps_every_head_and_replaces_only_the_wanted_ones() {
        let current = [
            head("DP-1", 0, mode(1920, 1080, 60)),
            head("HDMI-A-1", 1920, mode(1920, 1080, 60)),
        ];
        let changed = head("HDMI-A-1", 1920, mode(3840, 2160, 30));
        let unknown = head("DP-9", 0, mode(640, 480, 60));
        let merged = merge_settings(&current, &[changed.clone(), unknown]);
        assert_eq!(merged, vec![current[0].clone(), changed]);
    }

    #[test]
    fn a_remembered_mode_is_listed_exact_then_by_size_and_otherwise_custom() {
        let listed = [mode(1920, 1080, 60), mode(1920, 1080, 120), mode(1280, 720, 60)];
        assert_eq!(choose_mode(&listed, mode(1920, 1080, 120)), ModeChoice::Listed(1));
        assert_eq!(choose_mode(&listed, mode(1920, 1080, 100)), ModeChoice::Listed(1));
        assert_eq!(
            choose_mode(&listed, mode(800, 600, 60)),
            ModeChoice::Custom(mode(800, 600, 60))
        );
        assert_eq!(
            choose_mode(&[], mode(800, 600, 60)),
            ModeChoice::Custom(mode(800, 600, 60))
        );
    }

    #[test]
    fn a_snapshot_survives_the_trip_through_json() {
        let heads = vec![head("DP-1", -1920, mode(1920, 1080, 60))];
        let bytes = serde_json::to_vec(&heads).expect("settings serialize");
        assert_eq!(
            serde_json::from_slice::<Vec<HeadSetting>>(&bytes).ok(),
            Some(heads)
        );
    }
}
