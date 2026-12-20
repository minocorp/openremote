use openremote_media::{HostCondition, PermissionKind, SystemState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) missing_permissions: Vec<PermissionKind>,
    pub(crate) locked: bool,
    pub(crate) displays_asleep: bool,
}

pub(crate) fn system_state(facts: Facts) -> SystemState {
    let mut conditions: Vec<HostCondition> = facts
        .missing_permissions
        .iter()
        .map(|kind| match kind {
            PermissionKind::Screen => HostCondition::ScreenPermissionMissing,
            PermissionKind::Input => HostCondition::InputPermissionMissing,
        })
        .collect();
    if facts.locked && facts.displays_asleep {
        conditions.push(HostCondition::LockedUnviewable);
    }
    SystemState {
        conditions,
        missing_permissions: facts.missing_permissions,
        secure_desktop: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(missing_permissions: &[PermissionKind], locked: bool, displays_asleep: bool) -> Facts {
        Facts {
            missing_permissions: missing_permissions.to_vec(),
            locked,
            displays_asleep,
        }
    }

    #[test]
    fn a_ready_mac_reports_nothing() {
        assert_eq!(system_state(facts(&[], false, false)), SystemState::default());
    }

    #[test]
    fn missing_permissions_are_reported_as_conditions_and_kinds() {
        let state = system_state(facts(
            &[PermissionKind::Screen, PermissionKind::Input],
            false,
            false,
        ));
        assert_eq!(
            state.conditions,
            [
                HostCondition::ScreenPermissionMissing,
                HostCondition::InputPermissionMissing
            ]
        );
        assert_eq!(
            state.missing_permissions,
            [PermissionKind::Screen, PermissionKind::Input]
        );
    }

    #[test]
    fn a_locked_mac_is_unviewable_only_once_its_displays_sleep() {
        assert_eq!(system_state(facts(&[], true, false)).conditions, []);
        assert_eq!(
            system_state(facts(&[], true, true)).conditions,
            [HostCondition::LockedUnviewable]
        );
        assert_eq!(system_state(facts(&[], false, true)).conditions, []);
    }

    #[test]
    fn a_mac_never_reports_a_secure_desktop() {
        assert!(!system_state(facts(&[], true, true)).secure_desktop);
    }
}
