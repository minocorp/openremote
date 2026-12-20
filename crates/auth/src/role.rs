#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    View,
    Control,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ability {
    ScreenAndSound,
    Input,
    ClipboardAndFiles,
    ChangeDisplays,
}

impl Role {
    pub fn allows(self, ability: Ability) -> bool {
        ability == Ability::ScreenAndSound || self == Role::Control
    }
}

pub fn session_role(granted: Role, input_permission: bool) -> Role {
    if input_permission { granted } else { Role::View }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_may_only_watch_and_listen_while_control_may_do_everything() {
        let table = [
            (Role::View, Ability::ScreenAndSound, true),
            (Role::View, Ability::Input, false),
            (Role::View, Ability::ClipboardAndFiles, false),
            (Role::View, Ability::ChangeDisplays, false),
            (Role::Control, Ability::ScreenAndSound, true),
            (Role::Control, Ability::Input, true),
            (Role::Control, Ability::ClipboardAndFiles, true),
            (Role::Control, Ability::ChangeDisplays, true),
        ];
        for (role, ability, allowed) in table {
            assert_eq!(role.allows(ability), allowed, "{role:?} {ability:?}");
        }
    }

    #[test]
    fn a_host_without_input_permission_starts_everyone_as_view() {
        let table = [
            (Role::Control, true, Role::Control),
            (Role::View, true, Role::View),
            (Role::Control, false, Role::View),
            (Role::View, false, Role::View),
        ];
        for (granted, input_permission, expected) in table {
            assert_eq!(
                session_role(granted, input_permission),
                expected,
                "{granted:?} {input_permission}"
            );
        }
    }

    #[test]
    fn control_outranks_view() {
        assert!(Role::Control > Role::View);
    }
}
