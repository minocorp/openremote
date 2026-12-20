use std::io;

use openremote_auth::DenyHint;
use openremote_media::HostCondition;
use openremote_proto::ipc::{FailedReason, hostd_message};
use openremote_proto::{WireEnum, ui};
use openremote_tailnet::TailnetError;
use openremote_viewer::{Problem, Side, card_problem};

use crate::error::HostControlError;

pub(crate) type Kind = ui::problem::Problem;

pub(crate) fn classify(problem: Problem, hint: impl FnOnce() -> ui::DenyHint) -> Kind {
    match problem {
        Problem::HostOffline => offline(&[], 0),
        Problem::NotAllowed => Kind::NotAllowed(hint()),
        Problem::HostDisabled => Kind::HostDisabled(()),
        Problem::HostKeyChanged => Kind::HostKeyChanged(()),
        Problem::UpdateRequired(side) => Kind::UpdateRequired(side_of(side).into()),
        Problem::HostBusy(busy) => Kind::HostBusy(busy),
        Problem::BiometricUnsupported => Kind::BiometricUnsupported(()),
        Problem::BiometricInvalid => Kind::BiometricInvalid(()),
        Problem::ApprovalDenied => Kind::ApprovalDenied(()),
        Problem::ApprovalExpired => Kind::ApprovalExpired(()),
        Problem::PermissionMissing(kind) => Kind::PermissionMissing(kind.to_wire()),
        Problem::LockedUnviewable => Kind::LockedUnviewable(()),
        Problem::HostNeedsConsent => Kind::HostNeedsConsent(()),
        Problem::CaptureFailed => Kind::CaptureFailed(()),
        Problem::NoUsableCodec => Kind::NoUsableCodec(()),
        Problem::ConnectionLost => Kind::ConnectionLost(()),
        Problem::Unexpected(id) => Kind::Unexpected(id),
    }
}

fn side_of(side: Side) -> ui::Side {
    match side {
        Side::Viewer => ui::Side::Viewer,
        Side::Host => ui::Side::Host,
    }
}

pub(crate) fn hint(hint: DenyHint) -> ui::DenyHint {
    let hint = match hint {
        DenyHint::HostTagged { tags, grant } => {
            ui::deny_hint::Hint::HostTagged(ui::deny_hint::HostTagged { tags, grant })
        }
        DenyHint::OtherOwner(owner) => ui::deny_hint::Hint::OtherOwner(owner),
        DenyHint::Unknown => ui::deny_hint::Hint::Unknown(()),
    };
    ui::DenyHint { hint: Some(hint) }
}

pub(crate) fn unknown_hint() -> ui::DenyHint {
    hint(DenyHint::Unknown)
}

pub(crate) fn tailnet(error: &TailnetError) -> (ui::TailnetStatus, Kind) {
    match error {
        TailnetError::Unreachable(error) if error.kind() == io::ErrorKind::NotFound => {
            (ui::TailnetStatus::NotInstalled, Kind::TailscaleNotInstalled(()))
        }
        TailnetError::Unreachable(_) | TailnetError::NotRunning(_) => {
            (ui::TailnetStatus::Stopped, Kind::TailscaleStopped(()))
        }
        TailnetError::NeedsLogin => (ui::TailnetStatus::NeedsLogin, Kind::TailscaleNeedsLogin(())),
        TailnetError::AccessDenied(_) => (
            ui::TailnetStatus::Unspecified,
            unexpected("tailnet-access-denied"),
        ),
        TailnetError::PeerNotFound => (
            ui::TailnetStatus::Unspecified,
            unexpected("tailnet-peer-not-found"),
        ),
        TailnetError::Rejected { status, .. } => (
            ui::TailnetStatus::Unspecified,
            Kind::Unexpected(format!("tailnet-rejected-{status}")),
        ),
        TailnetError::BadResponse(_) => (ui::TailnetStatus::Unspecified, unexpected("tailnet-bad-response")),
        TailnetError::InvalidRequest(_) => (
            ui::TailnetStatus::Unspecified,
            unexpected("tailnet-invalid-request"),
        ),
    }
}

pub(crate) fn host_reply(reply: &hostd_message::Msg) -> Option<Kind> {
    let hostd_message::Msg::Failed(failed) = reply else {
        return None;
    };
    match FailedReason::try_from(failed.reason) {
        Ok(FailedReason::NotConsoleSession | FailedReason::NotAuthorized) => {
            Some(Kind::HostNotManageable(()))
        }
        Ok(FailedReason::NotFound) => None,
        Ok(FailedReason::Internal) => Some(unexpected("host-internal")),
        _ => Some(Kind::Unexpected(format!("host-failed-{}", failed.reason))),
    }
}

pub(crate) fn host_error(error: &HostControlError) -> Option<Kind> {
    match error {
        HostControlError::Refused(reply) => host_reply(reply),
        HostControlError::Unreachable(_) | HostControlError::Stopped => None,
        HostControlError::Ipc(_) => Some(unexpected("host-ipc")),
        HostControlError::Start(_) => Some(unexpected("host-start")),
        HostControlError::AlreadyStarted => Some(unexpected("host-already-started")),
    }
}

pub(crate) fn offline(conditions: &[HostCondition], last_seen_unix_s: i64) -> Kind {
    if conditions.contains(&HostCondition::UnattendedOff) {
        Kind::UnattendedRequired(())
    } else {
        Kind::HostOffline(ui::problem::HostOffline { last_seen_unix_s })
    }
}

pub(crate) fn card(conditions: &[HostCondition]) -> Option<Kind> {
    card_problem(conditions).map(|problem| classify(problem, unknown_hint))
}

pub(crate) fn unexpected(id: &str) -> Kind {
    Kind::Unexpected(id.to_owned())
}

#[cfg(test)]
mod tests {
    use openremote_media::PermissionKind;
    use openremote_proto::ipc::{Failed, HostStatus};
    use openremote_proto::wire;
    use openremote_tailnet::BackendState;

    use super::*;

    fn tagged() -> ui::DenyHint {
        hint(DenyHint::HostTagged {
            tags: vec!["tag:server".to_owned()],
            grant: "{\"src\":[\"alice@example.com\"]}".to_owned(),
        })
    }

    fn failed(reason: FailedReason) -> hostd_message::Msg {
        hostd_message::Msg::Failed(Failed {
            reason: reason.into(),
            detail: String::new(),
        })
    }

    fn screen() -> Kind {
        Kind::PermissionMissing(wire::PermissionKind::Screen.into())
    }

    #[test]
    fn every_viewer_problem_becomes_the_matching_screen_problem() {
        let busy = wire::Busy {
            device_name: "iPad".to_owned(),
            ..wire::Busy::default()
        };
        let table = [
            (
                Problem::HostOffline,
                Kind::HostOffline(ui::problem::HostOffline { last_seen_unix_s: 0 }),
            ),
            (Problem::NotAllowed, Kind::NotAllowed(tagged())),
            (Problem::HostDisabled, Kind::HostDisabled(())),
            (Problem::HostKeyChanged, Kind::HostKeyChanged(())),
            (
                Problem::UpdateRequired(Side::Viewer),
                Kind::UpdateRequired(ui::Side::Viewer.into()),
            ),
            (
                Problem::UpdateRequired(Side::Host),
                Kind::UpdateRequired(ui::Side::Host.into()),
            ),
            (Problem::HostBusy(busy.clone()), Kind::HostBusy(busy)),
            (Problem::BiometricUnsupported, Kind::BiometricUnsupported(())),
            (Problem::BiometricInvalid, Kind::BiometricInvalid(())),
            (Problem::ApprovalDenied, Kind::ApprovalDenied(())),
            (Problem::ApprovalExpired, Kind::ApprovalExpired(())),
            (Problem::PermissionMissing(PermissionKind::Screen), screen()),
            (
                Problem::PermissionMissing(PermissionKind::Input),
                Kind::PermissionMissing(wire::PermissionKind::Input.into()),
            ),
            (Problem::LockedUnviewable, Kind::LockedUnviewable(())),
            (Problem::HostNeedsConsent, Kind::HostNeedsConsent(())),
            (Problem::CaptureFailed, Kind::CaptureFailed(())),
            (Problem::NoUsableCodec, Kind::NoUsableCodec(())),
            (Problem::ConnectionLost, Kind::ConnectionLost(())),
            (
                Problem::Unexpected("rate-limited".to_owned()),
                Kind::Unexpected("rate-limited".to_owned()),
            ),
        ];
        for (problem, expected) in table {
            assert_eq!(classify(problem.clone(), tagged), expected, "{problem:?}");
        }
    }

    #[test]
    fn the_deny_hint_is_asked_for_only_when_the_host_did_not_allow_me() {
        let asked = std::cell::Cell::new(0);
        let count = || {
            asked.set(asked.get() + 1);
            unknown_hint()
        };
        classify(Problem::HostDisabled, count);
        assert_eq!(asked.get(), 0);
        classify(Problem::NotAllowed, count);
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn deny_hints_keep_the_tags_the_grant_and_the_owner() {
        let table = [
            (
                DenyHint::HostTagged {
                    tags: vec!["tag:server".to_owned()],
                    grant: "grant".to_owned(),
                },
                ui::deny_hint::Hint::HostTagged(ui::deny_hint::HostTagged {
                    tags: vec!["tag:server".to_owned()],
                    grant: "grant".to_owned(),
                }),
            ),
            (
                DenyHint::OtherOwner("Bob".to_owned()),
                ui::deny_hint::Hint::OtherOwner("Bob".to_owned()),
            ),
            (DenyHint::Unknown, ui::deny_hint::Hint::Unknown(())),
        ];
        for (given, expected) in table {
            assert_eq!(hint(given).hint, Some(expected));
        }
    }

    #[test]
    fn tailscale_errors_become_a_tailnet_status_and_a_screen_problem() {
        let table = [
            (
                TailnetError::Unreachable(io::Error::from(io::ErrorKind::NotFound)),
                ui::TailnetStatus::NotInstalled,
                Kind::TailscaleNotInstalled(()),
            ),
            (
                TailnetError::Unreachable(io::Error::from(io::ErrorKind::ConnectionRefused)),
                ui::TailnetStatus::Stopped,
                Kind::TailscaleStopped(()),
            ),
            (
                TailnetError::NotRunning(BackendState::Stopped),
                ui::TailnetStatus::Stopped,
                Kind::TailscaleStopped(()),
            ),
            (
                TailnetError::NeedsLogin,
                ui::TailnetStatus::NeedsLogin,
                Kind::TailscaleNeedsLogin(()),
            ),
            (
                TailnetError::AccessDenied("denied".to_owned()),
                ui::TailnetStatus::Unspecified,
                unexpected("tailnet-access-denied"),
            ),
            (
                TailnetError::PeerNotFound,
                ui::TailnetStatus::Unspecified,
                unexpected("tailnet-peer-not-found"),
            ),
            (
                TailnetError::Rejected {
                    status: 503,
                    message: String::new(),
                },
                ui::TailnetStatus::Unspecified,
                unexpected("tailnet-rejected-503"),
            ),
            (
                TailnetError::BadResponse("garbled".into()),
                ui::TailnetStatus::Unspecified,
                unexpected("tailnet-bad-response"),
            ),
        ];
        for (error, status, kind) in table {
            assert_eq!(tailnet(&error), (status, kind), "{error}");
        }
    }

    #[test]
    fn host_ipc_failures_follow_the_error_table() {
        let table = [
            (
                failed(FailedReason::NotConsoleSession),
                Some(Kind::HostNotManageable(())),
            ),
            (
                failed(FailedReason::NotAuthorized),
                Some(Kind::HostNotManageable(())),
            ),
            (failed(FailedReason::NotFound), None),
            (failed(FailedReason::Internal), Some(unexpected("host-internal"))),
            (
                failed(FailedReason::Unspecified),
                Some(unexpected("host-failed-0")),
            ),
            (hostd_message::Msg::Status(HostStatus::default()), None),
        ];
        for (reply, expected) in table {
            assert_eq!(host_reply(&reply), expected, "{reply:?}");
        }
    }

    #[test]
    fn host_control_errors_show_only_when_retrying_cannot_help() {
        let table = [
            (
                HostControlError::Unreachable(io::Error::from(io::ErrorKind::NotFound)),
                None,
            ),
            (HostControlError::Stopped, None),
            (
                HostControlError::Ipc("closed".to_owned()),
                Some(unexpected("host-ipc")),
            ),
            (
                HostControlError::Start("bind".to_owned()),
                Some(unexpected("host-start")),
            ),
            (
                HostControlError::AlreadyStarted,
                Some(unexpected("host-already-started")),
            ),
            (
                HostControlError::Refused(Box::new(failed(FailedReason::NotAuthorized))),
                Some(Kind::HostNotManageable(())),
            ),
            (
                HostControlError::Refused(Box::new(failed(FailedReason::NotFound))),
                None,
            ),
        ];
        for (error, expected) in table {
            assert_eq!(host_error(&error), expected, "{error}");
        }
    }

    #[test]
    fn host_conditions_show_on_cards_as_the_condition_table_says() {
        let table = [
            (HostCondition::ScreenPermissionMissing, Some(screen())),
            (HostCondition::InputPermissionMissing, None),
            (HostCondition::LockedUnviewable, Some(Kind::LockedUnviewable(()))),
            (HostCondition::ConsentRequired, Some(Kind::HostNeedsConsent(()))),
            (HostCondition::UnattendedOff, None),
        ];
        for (condition, expected) in table {
            assert_eq!(card(&[condition]), expected, "{condition:?}");
        }
    }

    #[test]
    fn an_offline_host_known_to_lack_unattended_mode_asks_for_it_instead() {
        assert_eq!(
            offline(&[HostCondition::UnattendedOff], 0),
            Kind::UnattendedRequired(())
        );
        assert_eq!(
            offline(&[HostCondition::LockedUnviewable], 0),
            Kind::HostOffline(ui::problem::HostOffline { last_seen_unix_s: 0 })
        );
    }
}
