use openremote_proto::ipc;

const EIS_PORTAL_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SessionType {
    X11,
    Wayland,
    #[default]
    Other,
}

impl SessionType {
    pub fn from_env_value(value: Option<&str>) -> Self {
        match value.map(str::to_ascii_lowercase).as_deref() {
            Some("x11") => Self::X11,
            Some("wayland") => Self::Wayland,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SessionFacts {
    pub system_mode: bool,
    pub session_type: SessionType,
    pub remote_desktop_version: Option<u32>,
    pub screencast: bool,
    pub virtual_input: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinuxBackend {
    Portal,
    Wlroots,
    X11,
    System,
}

pub fn select_backend(facts: &SessionFacts) -> Option<LinuxBackend> {
    let eis = facts
        .remote_desktop_version
        .is_some_and(|version| version >= EIS_PORTAL_VERSION);
    if facts.system_mode {
        Some(LinuxBackend::System)
    } else if facts.session_type == SessionType::X11 {
        Some(LinuxBackend::X11)
    } else if eis && facts.screencast {
        Some(LinuxBackend::Portal)
    } else if facts.screencast && facts.remote_desktop_version.is_none() && facts.virtual_input {
        Some(LinuxBackend::Wlroots)
    } else {
        None
    }
}

pub(crate) const fn unsupported_reason(
    backend: Option<LinuxBackend>,
    has_encoder: bool,
) -> Option<ipc::UnsupportedReason> {
    match (backend, has_encoder) {
        (None, _) => Some(ipc::UnsupportedReason::NoSupportedSession),
        (Some(_), false) => Some(ipc::UnsupportedReason::NoHardwareEncoder),
        (Some(_), true) => None,
    }
}

impl From<LinuxBackend> for ipc::Backend {
    fn from(backend: LinuxBackend) -> Self {
        match backend {
            LinuxBackend::Portal => Self::LinuxPortal,
            LinuxBackend::Wlroots => Self::LinuxWlroots,
            LinuxBackend::X11 => Self::LinuxX11,
            LinuxBackend::System => Self::LinuxSystem,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_needs_a_supported_session_first_and_then_a_hardware_encoder() {
        assert_eq!(
            unsupported_reason(None, true),
            Some(ipc::UnsupportedReason::NoSupportedSession)
        );
        assert_eq!(
            unsupported_reason(Some(LinuxBackend::Portal), false),
            Some(ipc::UnsupportedReason::NoHardwareEncoder)
        );
        assert_eq!(unsupported_reason(Some(LinuxBackend::X11), true), None);
    }

    fn wayland(remote_desktop_version: Option<u32>, screencast: bool, virtual_input: bool) -> SessionFacts {
        SessionFacts {
            system_mode: false,
            session_type: SessionType::Wayland,
            remote_desktop_version,
            screencast,
            virtual_input,
        }
    }

    #[test]
    fn the_backend_follows_the_selection_table() {
        let x11 = SessionFacts {
            session_type: SessionType::X11,
            ..SessionFacts::default()
        };
        let cases = [
            (x11, Some(LinuxBackend::X11)),
            (
                SessionFacts {
                    remote_desktop_version: Some(2),
                    screencast: true,
                    ..x11
                },
                Some(LinuxBackend::X11),
            ),
            (wayland(Some(2), true, false), Some(LinuxBackend::Portal)),
            (wayland(Some(3), true, true), Some(LinuxBackend::Portal)),
            (wayland(None, true, true), Some(LinuxBackend::Wlroots)),
            (wayland(Some(1), true, true), None),
            (wayland(None, true, false), None),
            (wayland(Some(2), false, false), None),
            (wayland(None, false, true), None),
            (SessionFacts::default(), None),
        ];
        for (facts, expected) in cases {
            assert_eq!(select_backend(&facts), expected, "{facts:?}");
        }
    }

    #[test]
    fn the_system_flag_wins_over_any_session() {
        for session_type in [SessionType::X11, SessionType::Wayland, SessionType::Other] {
            let facts = SessionFacts {
                system_mode: true,
                session_type,
                remote_desktop_version: Some(2),
                screencast: true,
                virtual_input: true,
            };
            assert_eq!(select_backend(&facts), Some(LinuxBackend::System));
        }
    }

    #[test]
    fn the_session_type_is_read_from_the_environment_value() {
        assert_eq!(SessionType::from_env_value(Some("x11")), SessionType::X11);
        assert_eq!(SessionType::from_env_value(Some("Wayland")), SessionType::Wayland);
        assert_eq!(SessionType::from_env_value(Some("tty")), SessionType::Other);
        assert_eq!(SessionType::from_env_value(None), SessionType::Other);
    }

    #[test]
    fn each_backend_is_reported_to_the_app_by_its_ipc_name() {
        assert_eq!(
            ipc::Backend::from(LinuxBackend::Portal),
            ipc::Backend::LinuxPortal
        );
        assert_eq!(
            ipc::Backend::from(LinuxBackend::Wlroots),
            ipc::Backend::LinuxWlroots
        );
        assert_eq!(ipc::Backend::from(LinuxBackend::X11), ipc::Backend::LinuxX11);
        assert_eq!(
            ipc::Backend::from(LinuxBackend::System),
            ipc::Backend::LinuxSystem
        );
    }
}
