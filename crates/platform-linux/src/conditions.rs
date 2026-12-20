use openremote_media::{HostCondition, PermissionKind, SystemState};

use crate::session::LinuxBackend;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Desktop {
    Gnome,
    Kde,
    #[default]
    Other,
}

impl Desktop {
    pub(crate) fn from_env_value(value: Option<&str>) -> Self {
        let names = value.unwrap_or_default().to_ascii_lowercase();
        let mut parts = names.split(':');
        if parts.clone().any(|part| part == "gnome") {
            Self::Gnome
        } else if parts.any(|part| part == "kde") {
            Self::Kde
        } else {
            Self::Other
        }
    }
}

pub(crate) fn capture_stops_when_locked(backend: LinuxBackend, desktop: Desktop) -> bool {
    backend == LinuxBackend::Portal && desktop == Desktop::Gnome
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct HostFacts {
    pub(crate) locked_unviewable: bool,
    pub(crate) consent_required: bool,
    pub(crate) input_granted: bool,
}

pub(crate) fn system_state(facts: HostFacts) -> SystemState {
    let mut conditions = Vec::new();
    let mut missing_permissions = Vec::new();
    if facts.consent_required {
        conditions.push(HostCondition::ConsentRequired);
    }
    if facts.locked_unviewable {
        conditions.push(HostCondition::LockedUnviewable);
    }
    if !facts.input_granted {
        conditions.push(HostCondition::InputPermissionMissing);
        missing_permissions.push(PermissionKind::Input);
    }
    conditions.sort();
    SystemState {
        conditions,
        missing_permissions,
        secure_desktop: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: HostFacts = HostFacts {
        locked_unviewable: false,
        consent_required: false,
        input_granted: true,
    };

    #[test]
    fn a_ready_host_reports_no_conditions() {
        assert_eq!(system_state(READY), SystemState::default());
    }

    #[test]
    fn conditions_follow_the_facts() {
        let cases = [
            (
                HostFacts {
                    consent_required: true,
                    ..READY
                },
                vec![HostCondition::ConsentRequired],
            ),
            (
                HostFacts {
                    locked_unviewable: true,
                    ..READY
                },
                vec![HostCondition::LockedUnviewable],
            ),
            (
                HostFacts {
                    input_granted: false,
                    locked_unviewable: true,
                    consent_required: true,
                },
                vec![
                    HostCondition::InputPermissionMissing,
                    HostCondition::LockedUnviewable,
                    HostCondition::ConsentRequired,
                ],
            ),
        ];
        for (facts, conditions) in cases {
            assert_eq!(system_state(facts).conditions, conditions, "{facts:?}");
        }
    }

    #[test]
    fn missing_input_is_also_a_missing_permission() {
        let state = system_state(HostFacts {
            input_granted: false,
            ..READY
        });
        assert_eq!(state.missing_permissions, vec![PermissionKind::Input]);
        assert!(!state.secure_desktop);
    }

    #[test]
    fn only_gnome_through_the_portal_refuses_capture_while_locked() {
        let cases = [
            (LinuxBackend::Portal, Desktop::Gnome, true),
            (LinuxBackend::Portal, Desktop::Kde, false),
            (LinuxBackend::X11, Desktop::Gnome, false),
            (LinuxBackend::Wlroots, Desktop::Other, false),
            (LinuxBackend::System, Desktop::Gnome, false),
        ];
        for (backend, desktop, stops) in cases {
            assert_eq!(
                capture_stops_when_locked(backend, desktop),
                stops,
                "{backend:?} {desktop:?}"
            );
        }
    }

    #[test]
    fn the_desktop_is_read_from_the_current_desktop_list() {
        let cases = [
            (Some("GNOME"), Desktop::Gnome),
            (Some("ubuntu:GNOME"), Desktop::Gnome),
            (Some("KDE"), Desktop::Kde),
            (Some("sway"), Desktop::Other),
            (Some("GNOME-Flashback:GNOME"), Desktop::Gnome),
            (Some("X-Cinnamon"), Desktop::Other),
            (None, Desktop::Other),
        ];
        for (value, desktop) in cases {
            assert_eq!(Desktop::from_env_value(value), desktop, "{value:?}");
        }
    }
}
