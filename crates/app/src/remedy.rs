use openremote_auth::Fingerprint;
use openremote_proto::{ui, wire};
use openremote_text::problem_key;

use crate::problem::Kind;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Subject<'a> {
    pub(crate) machine: &'a str,
    pub(crate) os: wire::Os,
    pub(crate) ended: Option<u64>,
    pub(crate) pinned: Option<&'a Fingerprint>,
    pub(crate) retry: Option<&'a ui::Intent>,
}

impl Subject<'_> {
    pub(crate) const SCREEN: Subject<'static> = Subject {
        machine: "",
        os: wire::Os::Unspecified,
        ended: None,
        pinned: None,
        retry: None,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fix {
    Help,
    Notify,
    CopyGrant,
    Connect,
    Diagnostics,
    Close,
    HostKey,
    Retry,
}

pub(crate) fn problem(kind: Kind, subject: &Subject<'_>) -> ui::Problem {
    let remedy = for_problem(&kind, subject);
    ui::Problem {
        problem: Some(kind),
        remedy: Some(remedy),
        ..ui::Problem::default()
    }
}

fn problem_fix(kind: &Kind) -> Fix {
    match kind {
        Kind::HostOffline(_) => Fix::Notify,
        Kind::NotAllowed(ui::DenyHint {
            hint: Some(ui::deny_hint::Hint::HostTagged(_)),
        }) => Fix::CopyGrant,
        Kind::HostKeyChanged(()) => Fix::HostKey,
        Kind::HostBusy(_)
        | Kind::BiometricUnsupported(())
        | Kind::ApprovalDenied(())
        | Kind::PairingCodeInvalid(())
        | Kind::NameNotFound(())
        | Kind::PairingKeyMismatch(()) => Fix::Close,
        Kind::HostUnreachable(()) => Fix::Retry,
        Kind::BiometricInvalid(())
        | Kind::ApprovalExpired(())
        | Kind::CaptureFailed(())
        | Kind::ConnectionLost(()) => Fix::Connect,
        Kind::Unexpected(_) => Fix::Diagnostics,
        Kind::TailscaleNotInstalled(())
        | Kind::TailscaleStopped(())
        | Kind::TailscaleNeedsLogin(())
        | Kind::UnattendedRequired(())
        | Kind::NotAllowed(_)
        | Kind::HostDisabled(())
        | Kind::UpdateRequired(_)
        | Kind::PermissionMissing(_)
        | Kind::LockedUnviewable(())
        | Kind::HostNeedsConsent(())
        | Kind::NoUsableCodec(())
        | Kind::Relayed(())
        | Kind::HostNotManageable(()) => Fix::Help,
    }
}

pub(crate) fn for_problem(kind: &Kind, subject: &Subject<'_>) -> ui::Remedy {
    let key = problem_key(kind);
    let linux = matches!(kind, Kind::LockedUnviewable(())) && subject.os == wire::Os::Linux;
    let label = if linux {
        format!("{key}.action_linux")
    } else {
        format!("{key}.action")
    };
    remedy(label, key, problem_fix(kind), subject)
}

fn end_entry(reason: wire::EndReason) -> Option<(&'static str, Fix)> {
    match reason {
        wire::EndReason::TakenOver => Some(("end.taken_over", Fix::Connect)),
        wire::EndReason::HostEnded => Some(("end.host_ended", Fix::Close)),
        wire::EndReason::HostDisabled => Some(("end.host_disabled", Fix::Close)),
        wire::EndReason::AccessRevoked => Some(("end.access_revoked", Fix::Help)),
        wire::EndReason::CaptureLost => Some(("end.capture_lost", Fix::Connect)),
        wire::EndReason::HostShuttingDown => Some(("end.host_shutting_down", Fix::Notify)),
        wire::EndReason::ViewerLeft | wire::EndReason::RoleChanged | wire::EndReason::Unspecified => None,
    }
}

pub(crate) fn is_silent(reason: wire::EndReason) -> bool {
    end_entry(reason).is_none()
}

pub(crate) fn for_reason(reason: wire::EndReason, subject: &Subject<'_>) -> Option<ui::Remedy> {
    let (key, fix) = end_entry(reason)?;
    Some(remedy(format!("{key}.action"), key, fix, subject))
}

fn remedy(label: String, key: &str, fix: Fix, subject: &Subject<'_>) -> ui::Remedy {
    let machine = || subject.machine.to_owned();
    let action = match fix {
        Fix::Help => send(ui::intent::Intent::OpenHelp(key.to_owned())),
        Fix::Notify => send(ui::intent::Intent::NotifyWhenOnline(machine())),
        Fix::CopyGrant => send(ui::intent::Intent::CopyGrant(machine())),
        Fix::Connect => send(ui::intent::Intent::Connect(machine())),
        Fix::Diagnostics => send(ui::intent::Intent::CopyDiagnostics(())),
        Fix::Close => subject.ended.map_or(ui::remedy::Action::Close(()), |session| {
            send(ui::intent::Intent::DismissSession(session))
        }),
        Fix::HostKey => ui::remedy::Action::HostKey(ui::HostKeyDetails {
            pinned: subject.pinned.map_or_default(ToString::to_string),
            forget: Some(intent(ui::intent::Intent::ForgetHostKey(machine()))),
        }),
        Fix::Retry => subject.retry.map_or(ui::remedy::Action::Close(()), |retry| {
            ui::remedy::Action::Send(retry.clone())
        }),
    };
    ui::Remedy {
        label,
        action: Some(action),
        ..ui::Remedy::default()
    }
}

pub(crate) fn intent(intent: ui::intent::Intent) -> ui::Intent {
    ui::Intent { intent: Some(intent) }
}

fn send(value: ui::intent::Intent) -> ui::remedy::Action {
    ui::remedy::Action::Send(intent(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Language, text};

    fn kinds() -> Vec<Kind> {
        let hint = |hint| ui::DenyHint { hint: Some(hint) };
        vec![
            Kind::TailscaleNotInstalled(()),
            Kind::TailscaleStopped(()),
            Kind::TailscaleNeedsLogin(()),
            Kind::HostOffline(ui::problem::HostOffline::default()),
            Kind::UnattendedRequired(()),
            Kind::NotAllowed(hint(ui::deny_hint::Hint::HostTagged(
                ui::deny_hint::HostTagged::default(),
            ))),
            Kind::NotAllowed(hint(ui::deny_hint::Hint::OtherOwner("Bob".to_owned()))),
            Kind::NotAllowed(hint(ui::deny_hint::Hint::Unknown(()))),
            Kind::HostDisabled(()),
            Kind::HostKeyChanged(()),
            Kind::UpdateRequired(ui::Side::Viewer.into()),
            Kind::UpdateRequired(ui::Side::Host.into()),
            Kind::HostBusy(wire::Busy::default()),
            Kind::BiometricUnsupported(()),
            Kind::BiometricInvalid(()),
            Kind::ApprovalDenied(()),
            Kind::ApprovalExpired(()),
            Kind::PermissionMissing(wire::PermissionKind::Screen.into()),
            Kind::PermissionMissing(wire::PermissionKind::Input.into()),
            Kind::LockedUnviewable(()),
            Kind::HostNeedsConsent(()),
            Kind::CaptureFailed(()),
            Kind::NoUsableCodec(()),
            Kind::Relayed(()),
            Kind::ConnectionLost(()),
            Kind::HostNotManageable(()),
            Kind::Unexpected("store-load".to_owned()),
            Kind::PairingCodeInvalid(()),
            Kind::NameNotFound(()),
            Kind::HostUnreachable(()),
            Kind::PairingKeyMismatch(()),
        ]
    }

    fn card(machine: &str) -> Subject<'_> {
        Subject {
            machine,
            os: wire::Os::Macos,
            ended: None,
            pinned: None,
            retry: None,
        }
    }

    fn sent(remedy: &ui::Remedy) -> Option<ui::intent::Intent> {
        match &remedy.action {
            Some(ui::remedy::Action::Send(intent)) => intent.intent.clone(),
            _ => None,
        }
    }

    #[test]
    fn every_problem_has_a_title_and_a_button_label_in_both_languages() {
        for kind in kinds() {
            let key = problem_key(&kind);
            let remedy = for_problem(&kind, &card("node-mini"));
            for language in [Language::En, Language::Ko] {
                assert!(text(language, &format!("{key}.title")).is_some(), "{key}");
                assert!(text(language, &remedy.label).is_some(), "{}", remedy.label);
            }
        }
    }

    #[test]
    fn each_problem_button_does_what_its_label_says() {
        use ui::intent::Intent;
        let mini = || "node-mini".to_owned();
        let help = |key: &str| Some(Intent::OpenHelp(key.to_owned()));
        let table = [
            (
                Kind::TailscaleNotInstalled(()),
                help("problem.tailscale_not_installed"),
            ),
            (
                Kind::HostOffline(ui::problem::HostOffline::default()),
                Some(Intent::NotifyWhenOnline(mini())),
            ),
            (
                Kind::NotAllowed(ui::DenyHint {
                    hint: Some(ui::deny_hint::Hint::HostTagged(
                        ui::deny_hint::HostTagged::default(),
                    )),
                }),
                Some(Intent::CopyGrant(mini())),
            ),
            (
                Kind::NotAllowed(ui::DenyHint {
                    hint: Some(ui::deny_hint::Hint::OtherOwner("Bob".to_owned())),
                }),
                help("problem.not_allowed.other_owner"),
            ),
            (Kind::BiometricInvalid(()), Some(Intent::Connect(mini()))),
            (Kind::ApprovalExpired(()), Some(Intent::Connect(mini()))),
            (Kind::CaptureFailed(()), Some(Intent::Connect(mini()))),
            (Kind::ConnectionLost(()), Some(Intent::Connect(mini()))),
            (
                Kind::Unexpected("x".to_owned()),
                Some(Intent::CopyDiagnostics(())),
            ),
            (Kind::Relayed(()), help("problem.relayed")),
            (
                Kind::UpdateRequired(ui::Side::Host.into()),
                help("problem.update_required.host"),
            ),
            (
                Kind::PermissionMissing(wire::PermissionKind::Input.into()),
                help("problem.permission_missing.input"),
            ),
        ];
        for (kind, expected) in table {
            assert_eq!(
                sent(&for_problem(&kind, &card("node-mini"))),
                expected,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_close_button_closes_the_card_problem_or_dismisses_the_ended_session() {
        for kind in [
            Kind::HostBusy(wire::Busy::default()),
            Kind::BiometricUnsupported(()),
            Kind::ApprovalDenied(()),
        ] {
            assert_eq!(
                for_problem(&kind, &card("node-mini")).action,
                Some(ui::remedy::Action::Close(()))
            );
            let ended = Subject {
                ended: Some(7),
                ..card("node-mini")
            };
            assert_eq!(
                sent(&for_problem(&kind, &ended)),
                Some(ui::intent::Intent::DismissSession(7))
            );
        }
    }

    #[test]
    fn a_pairing_that_got_no_answer_offers_to_try_the_same_request_again() {
        let retry = intent(ui::intent::Intent::AddMachineByName("mac-mini".to_owned()));
        let subject = Subject {
            retry: Some(&retry),
            ..card("")
        };
        let remedy = for_problem(&Kind::HostUnreachable(()), &subject);
        assert_eq!(remedy.label, "problem.host_unreachable.action");
        assert_eq!(remedy.action, Some(ui::remedy::Action::Send(retry)));
        assert_eq!(
            for_problem(&Kind::HostUnreachable(()), &card("")).action,
            Some(ui::remedy::Action::Close(()))
        );
    }

    #[test]
    fn pairing_codes_names_and_keys_that_do_not_fit_only_close() {
        for kind in [
            Kind::PairingCodeInvalid(()),
            Kind::NameNotFound(()),
            Kind::PairingKeyMismatch(()),
        ] {
            assert_eq!(
                for_problem(&kind, &card("")).action,
                Some(ui::remedy::Action::Close(())),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_changed_host_key_shows_the_pinned_fingerprint_and_a_way_to_forget_it() {
        let pinned = Fingerprint([7; 32]);
        let subject = Subject {
            pinned: Some(&pinned),
            ..card("node-mini")
        };
        let remedy = for_problem(&Kind::HostKeyChanged(()), &subject);
        assert_eq!(remedy.label, "problem.host_key_changed.action");
        assert_eq!(
            remedy.action,
            Some(ui::remedy::Action::HostKey(ui::HostKeyDetails {
                pinned: pinned.to_string(),
                forget: Some(intent(ui::intent::Intent::ForgetHostKey("node-mini".to_owned()))),
            }))
        );
    }

    #[test]
    fn a_locked_linux_host_explains_system_mode_instead() {
        let linux = Subject {
            os: wire::Os::Linux,
            ..card("node-pc")
        };
        assert_eq!(
            for_problem(&Kind::LockedUnviewable(()), &linux).label,
            "problem.locked_unviewable.action_linux"
        );
        assert_eq!(
            for_problem(&Kind::LockedUnviewable(()), &card("node-mini")).label,
            "problem.locked_unviewable.action"
        );
    }

    #[test]
    fn a_problem_carries_its_remedy() {
        let shown = problem(Kind::HostDisabled(()), &card("node-mini"));
        assert_eq!(shown.problem, Some(Kind::HostDisabled(())));
        assert_eq!(
            shown.remedy.and_then(|remedy| sent(&remedy)),
            Some(ui::intent::Intent::OpenHelp("problem.host_disabled".to_owned()))
        );
    }

    #[test]
    fn every_end_reason_with_words_offers_its_button() {
        use ui::intent::Intent;
        let ended = Subject {
            ended: Some(3),
            ..card("node-mini")
        };
        let mini = || "node-mini".to_owned();
        let table = [
            (wire::EndReason::TakenOver, Some(Intent::Connect(mini()))),
            (wire::EndReason::HostEnded, Some(Intent::DismissSession(3))),
            (wire::EndReason::HostDisabled, Some(Intent::DismissSession(3))),
            (
                wire::EndReason::AccessRevoked,
                Some(Intent::OpenHelp("end.access_revoked".to_owned())),
            ),
            (wire::EndReason::CaptureLost, Some(Intent::Connect(mini()))),
            (
                wire::EndReason::HostShuttingDown,
                Some(Intent::NotifyWhenOnline(mini())),
            ),
        ];
        for (reason, expected) in table {
            let remedy = for_reason(reason, &ended).unwrap();
            assert_eq!(sent(&remedy), expected, "{reason:?}");
            assert!(text(Language::En, &remedy.label).is_some(), "{}", remedy.label);
            assert!(text(Language::Ko, &remedy.label).is_some(), "{}", remedy.label);
        }
        for silent in [
            wire::EndReason::ViewerLeft,
            wire::EndReason::RoleChanged,
            wire::EndReason::Unspecified,
        ] {
            assert_eq!(for_reason(silent, &ended), None);
        }
    }
}
