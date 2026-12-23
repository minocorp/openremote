use openremote_proto::ui;

const DEVICE_CONTROL: (u32, u32) = (27, 0);
const OVERRIDE: (u32, u32) = (27, 3);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Surroundings {
    pub os_version: (u32, u32),
    pub controls_some_apps_only: bool,
    pub tailscale_app_url: Option<String>,
}

pub type Survey = dyn Fn() -> Surroundings + Send + Sync;

impl Surroundings {
    pub(crate) fn input_access(&self) -> ui::InputAccess {
        if self.controls_some_apps_only {
            ui::InputAccess::OverrideLimited
        } else if self.os_version >= OVERRIDE {
            ui::InputAccess::Override
        } else if self.os_version >= DEVICE_CONTROL {
            ui::InputAccess::DeviceControl
        } else {
            ui::InputAccess::Unspecified
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(os_version: (u32, u32)) -> Surroundings {
        Surroundings {
            os_version,
            ..Surroundings::default()
        }
    }

    #[test]
    fn the_input_permission_has_the_name_this_macos_gives_it() {
        let cases = [
            ((0, 0), ui::InputAccess::Unspecified),
            ((15, 7), ui::InputAccess::Unspecified),
            ((26, 6), ui::InputAccess::Unspecified),
            ((27, 0), ui::InputAccess::DeviceControl),
            ((27, 2), ui::InputAccess::DeviceControl),
            ((27, 3), ui::InputAccess::Override),
            ((28, 0), ui::InputAccess::Override),
        ];
        for (version, expected) in cases {
            assert_eq!(on(version).input_access(), expected, "{version:?}");
        }
    }

    #[test]
    fn control_of_some_apps_only_is_named_as_such() {
        let limited = Surroundings {
            controls_some_apps_only: true,
            ..on((27, 3))
        };
        assert_eq!(limited.input_access(), ui::InputAccess::OverrideLimited);
    }
}
