use openremote_proto::ipc::{
    Diagnostics, Done, Failed, FailedReason, HostSettings, HostStatus, SetupStep, app_message, hostd_message,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Subscribe,
    SetEnabled(bool),
    SetHostSettings(HostSettings),
    DecideApproval { key: [u8; 32], approve: bool },
    RemoveApprovedDevice { key: [u8; 32] },
    EndSession,
    RunSetupStep(SetupStep),
    GetDiagnostics,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Done,
    Failed { reason: FailedReason, detail: String },
    Status(Box<HostStatus>),
    Diagnostics(String),
}

impl Request {
    pub fn from_ipc(msg: app_message::Msg) -> Result<Self, Reply> {
        Ok(match msg {
            app_message::Msg::Subscribe(_) => Self::Subscribe,
            app_message::Msg::SetEnabled(set) => Self::SetEnabled(set.enabled),
            app_message::Msg::SetHostSettings(set) => {
                Self::SetHostSettings(set.settings.ok_or_else(|| malformed("settings are missing"))?)
            }
            app_message::Msg::DecideApproval(decide) => Self::DecideApproval {
                key: key(&decide.key_sha256)?,
                approve: decide.approve,
            },
            app_message::Msg::RemoveApprovedDevice(remove) => Self::RemoveApprovedDevice {
                key: key(&remove.key_sha256)?,
            },
            app_message::Msg::EndSession(_) => Self::EndSession,
            app_message::Msg::RunSetupStep(run) => match SetupStep::try_from(run.step) {
                Ok(SetupStep::Unspecified) | Err(_) => return Err(not_found("unknown setup step")),
                Ok(step) => Self::RunSetupStep(step),
            },
            app_message::Msg::GetDiagnostics(_) => Self::GetDiagnostics,
        })
    }
}

impl Reply {
    pub fn into_ipc(self) -> hostd_message::Msg {
        match self {
            Self::Done => hostd_message::Msg::Done(Done {}),
            Self::Failed { reason, detail } => hostd_message::Msg::Failed(Failed {
                reason: reason.into(),
                detail,
            }),
            Self::Status(status) => hostd_message::Msg::Status(*status),
            Self::Diagnostics(text) => hostd_message::Msg::Diagnostics(Diagnostics { text }),
        }
    }
}

fn key(bytes: &[u8]) -> Result<[u8; 32], Reply> {
    bytes
        .try_into()
        .map_err(|_| not_found("key is not a SHA-256 digest"))
}

fn not_found(detail: &str) -> Reply {
    Reply::Failed {
        reason: FailedReason::NotFound,
        detail: detail.to_owned(),
    }
}

fn malformed(detail: &str) -> Reply {
    Reply::Failed {
        reason: FailedReason::Internal,
        detail: detail.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use openremote_proto::ipc::{
        DecideApproval, EndSession, GetDiagnostics, RemoveApprovedDevice, RunSetupStep, SetEnabled,
        SetHostSettings, Subscribe,
    };

    use super::*;

    #[test]
    fn every_app_request_maps_to_one_runtime_request() {
        let settings = HostSettings {
            require_biometric: true,
            lock_on_end: false,
        };
        let cases = [
            (app_message::Msg::Subscribe(Subscribe {}), Request::Subscribe),
            (
                app_message::Msg::SetEnabled(SetEnabled { enabled: true }),
                Request::SetEnabled(true),
            ),
            (
                app_message::Msg::SetHostSettings(SetHostSettings {
                    settings: Some(settings),
                }),
                Request::SetHostSettings(settings),
            ),
            (
                app_message::Msg::DecideApproval(DecideApproval {
                    key_sha256: vec![7; 32].into(),
                    approve: true,
                }),
                Request::DecideApproval {
                    key: [7; 32],
                    approve: true,
                },
            ),
            (
                app_message::Msg::RemoveApprovedDevice(RemoveApprovedDevice {
                    key_sha256: vec![9; 32].into(),
                }),
                Request::RemoveApprovedDevice { key: [9; 32] },
            ),
            (app_message::Msg::EndSession(EndSession {}), Request::EndSession),
            (
                app_message::Msg::RunSetupStep(RunSetupStep {
                    step: SetupStep::PortalConsent.into(),
                }),
                Request::RunSetupStep(SetupStep::PortalConsent),
            ),
            (
                app_message::Msg::GetDiagnostics(GetDiagnostics {}),
                Request::GetDiagnostics,
            ),
        ];
        for (message, expected) in cases {
            assert_eq!(Request::from_ipc(message), Ok(expected));
        }
    }

    #[test]
    fn malformed_requests_are_answered_with_a_failure() {
        let short_key = app_message::Msg::DecideApproval(DecideApproval {
            key_sha256: vec![1; 31].into(),
            approve: false,
        });
        let no_step = app_message::Msg::RunSetupStep(RunSetupStep { step: 0 });
        let no_settings = app_message::Msg::SetHostSettings(SetHostSettings { settings: None });
        for (message, reason) in [
            (short_key, FailedReason::NotFound),
            (no_step, FailedReason::NotFound),
            (no_settings, FailedReason::Internal),
        ] {
            assert!(
                matches!(Request::from_ipc(message), Err(Reply::Failed { reason: got, .. }) if got == reason)
            );
        }
    }

    #[test]
    fn every_reply_maps_to_one_hostd_message() {
        assert_eq!(Reply::Done.into_ipc(), hostd_message::Msg::Done(Done {}));
        assert_eq!(
            Reply::Failed {
                reason: FailedReason::NotFound,
                detail: "gone".to_owned()
            }
            .into_ipc(),
            hostd_message::Msg::Failed(Failed {
                reason: FailedReason::NotFound.into(),
                detail: "gone".to_owned()
            })
        );
        assert_eq!(
            Reply::Status(Box::default()).into_ipc(),
            hostd_message::Msg::Status(HostStatus::default())
        );
        assert_eq!(
            Reply::Diagnostics("ring".to_owned()).into_ipc(),
            hostd_message::Msg::Diagnostics(Diagnostics {
                text: "ring".to_owned()
            })
        );
    }
}
