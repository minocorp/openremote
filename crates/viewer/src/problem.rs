use openremote_media::{CallError, HostCondition, PermissionKind};
use openremote_proto::{WireEnum, wire};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Viewer,
    Host,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    HostOffline,
    NotAllowed,
    HostDisabled,
    HostKeyChanged,
    UpdateRequired(Side),
    HostBusy(wire::Busy),
    BiometricUnsupported,
    BiometricInvalid,
    ApprovalDenied,
    ApprovalExpired,
    PermissionMissing(PermissionKind),
    LockedUnviewable,
    HostNeedsConsent,
    CaptureFailed,
    NoUsableCodec,
    ConnectionLost,
    Unexpected(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndCause {
    Problem(Problem),
    Reason {
        reason: wire::EndReason,
        by_device: String,
    },
}

impl EndCause {
    pub(crate) fn quiet() -> Self {
        Self::Reason {
            reason: wire::EndReason::ViewerLeft,
            by_device: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Rejection {
    RateLimited,
    Problem(Problem),
}

pub(crate) fn rejection(reason: i32) -> Rejection {
    let problem = match wire::RejectReason::try_from(reason) {
        Ok(wire::RejectReason::RateLimited) => return Rejection::RateLimited,
        Ok(wire::RejectReason::NotAllowed) => Problem::NotAllowed,
        Ok(wire::RejectReason::HostDisabled) => Problem::HostDisabled,
        Ok(wire::RejectReason::ViewerTooOld) => Problem::UpdateRequired(Side::Viewer),
        Ok(wire::RejectReason::Internal) => unexpected("reject-internal"),
        _ => unexpected(&format!("reject-{reason}")),
    };
    Rejection::Problem(problem)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    Problem(Problem),
    TakeOver(wire::Busy),
    Authenticate,
    AwaitApproval,
}

pub(crate) fn refusal(refused: &wire::StartRefused) -> Refusal {
    use wire::StartRefusedReason as Reason;
    let problem = match Reason::try_from(refused.reason) {
        Ok(Reason::Busy) => {
            let busy = refused.busy.clone().unwrap_or_default();
            return if busy.can_take_over {
                Refusal::TakeOver(busy)
            } else {
                Refusal::Problem(Problem::HostBusy(busy))
            };
        }
        Ok(Reason::BiometricRequired) => return Refusal::Authenticate,
        Ok(Reason::BiometricNotApproved) => return Refusal::AwaitApproval,
        Ok(Reason::BiometricInvalid) => Problem::BiometricInvalid,
        Ok(Reason::PermissionMissing) => Problem::PermissionMissing(
            PermissionKind::from_wire(refused.permission).unwrap_or(PermissionKind::Screen),
        ),
        Ok(Reason::LockedUnviewable) => Problem::LockedUnviewable,
        Ok(Reason::ConsentRequired) => Problem::HostNeedsConsent,
        Ok(Reason::CaptureFailed) => Problem::CaptureFailed,
        Ok(Reason::NoUsableCodec) => Problem::NoUsableCodec,
        _ => unexpected(&format!("start-refused-{}", refused.reason)),
    };
    Refusal::Problem(problem)
}

pub(crate) fn approval(outcome: i32) -> Option<Problem> {
    match wire::ApprovalOutcome::try_from(outcome) {
        Ok(wire::ApprovalOutcome::Approved) => None,
        Ok(wire::ApprovalOutcome::Denied) => Some(Problem::ApprovalDenied),
        Ok(wire::ApprovalOutcome::Expired) => Some(Problem::ApprovalExpired),
        _ => Some(unexpected(&format!("approval-{outcome}"))),
    }
}

pub(crate) fn present_problem(error: &CallError) -> Problem {
    match error {
        CallError::Unsupported => Problem::NoUsableCodec,
        _ => unexpected("present-failed"),
    }
}

pub(crate) fn unexpected(id: &str) -> Problem {
    Problem::Unexpected(id.to_owned())
}

pub fn card_problem(conditions: &[HostCondition]) -> Option<Problem> {
    conditions.iter().find_map(|condition| match condition {
        HostCondition::ScreenPermissionMissing => Some(Problem::PermissionMissing(PermissionKind::Screen)),
        HostCondition::LockedUnviewable => Some(Problem::LockedUnviewable),
        HostCondition::ConsentRequired => Some(Problem::HostNeedsConsent),
        HostCondition::InputPermissionMissing | HostCondition::UnattendedOff => None,
    })
}

pub fn session_notice(conditions: &[HostCondition]) -> Option<Problem> {
    conditions.iter().find_map(|condition| match condition {
        HostCondition::InputPermissionMissing => Some(Problem::PermissionMissing(PermissionKind::Input)),
        HostCondition::LockedUnviewable => Some(Problem::LockedUnviewable),
        HostCondition::ScreenPermissionMissing
        | HostCondition::ConsentRequired
        | HostCondition::UnattendedOff => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(reason: wire::StartRefusedReason) -> wire::StartRefused {
        wire::StartRefused {
            reason: reason as i32,
            busy: None,
            permission: 0,
        }
    }

    #[test]
    fn every_reject_reason_has_a_classification() {
        let cases = [
            (
                wire::RejectReason::NotAllowed,
                Rejection::Problem(Problem::NotAllowed),
            ),
            (
                wire::RejectReason::HostDisabled,
                Rejection::Problem(Problem::HostDisabled),
            ),
            (
                wire::RejectReason::ViewerTooOld,
                Rejection::Problem(Problem::UpdateRequired(Side::Viewer)),
            ),
            (wire::RejectReason::RateLimited, Rejection::RateLimited),
            (
                wire::RejectReason::Internal,
                Rejection::Problem(unexpected("reject-internal")),
            ),
        ];
        for (reason, expected) in cases {
            assert_eq!(rejection(reason as i32), expected, "{reason:?}");
        }
        assert_eq!(rejection(99), Rejection::Problem(unexpected("reject-99")));
    }

    #[test]
    fn every_start_refusal_has_a_classification() {
        use wire::StartRefusedReason as Reason;
        let cases = [
            (Reason::BiometricRequired, Refusal::Authenticate),
            (Reason::BiometricNotApproved, Refusal::AwaitApproval),
            (
                Reason::BiometricInvalid,
                Refusal::Problem(Problem::BiometricInvalid),
            ),
            (
                Reason::PermissionMissing,
                Refusal::Problem(Problem::PermissionMissing(PermissionKind::Screen)),
            ),
            (
                Reason::LockedUnviewable,
                Refusal::Problem(Problem::LockedUnviewable),
            ),
            (
                Reason::ConsentRequired,
                Refusal::Problem(Problem::HostNeedsConsent),
            ),
            (Reason::CaptureFailed, Refusal::Problem(Problem::CaptureFailed)),
            (Reason::NoUsableCodec, Refusal::Problem(Problem::NoUsableCodec)),
            (
                Reason::Unspecified,
                Refusal::Problem(unexpected("start-refused-0")),
            ),
        ];
        for (reason, expected) in cases {
            assert_eq!(refusal(&refused(reason)), expected, "{reason:?}");
        }
    }

    #[test]
    fn busy_depends_on_whether_the_host_lets_this_device_take_over() {
        let mut busy = refused(wire::StartRefusedReason::Busy);
        let mut holder = wire::Busy {
            device_name: "MacBook".into(),
            ..wire::Busy::default()
        };
        busy.busy = Some(holder.clone());
        assert_eq!(
            refusal(&busy),
            Refusal::Problem(Problem::HostBusy(holder.clone()))
        );
        holder.can_take_over = true;
        busy.busy = Some(holder.clone());
        assert_eq!(refusal(&busy), Refusal::TakeOver(holder));
    }

    #[test]
    fn permission_refusals_name_the_missing_permission() {
        let mut missing = refused(wire::StartRefusedReason::PermissionMissing);
        missing.permission = wire::PermissionKind::Input as i32;
        assert_eq!(
            refusal(&missing),
            Refusal::Problem(Problem::PermissionMissing(PermissionKind::Input))
        );
    }

    #[test]
    fn approval_outcomes_map_to_problems_except_approval() {
        assert_eq!(approval(wire::ApprovalOutcome::Approved as i32), None);
        assert_eq!(
            approval(wire::ApprovalOutcome::Denied as i32),
            Some(Problem::ApprovalDenied)
        );
        assert_eq!(
            approval(wire::ApprovalOutcome::Expired as i32),
            Some(Problem::ApprovalExpired)
        );
        assert_eq!(approval(0), Some(unexpected("approval-0")));
    }

    #[test]
    fn a_presenter_that_cannot_show_the_format_is_no_usable_codec_and_anything_else_is_unexpected() {
        assert_eq!(present_problem(&CallError::Unsupported), Problem::NoUsableCodec);
        for error in [
            CallError::TimedOut,
            CallError::Disconnected,
            CallError::NotFound,
            CallError::PermissionDenied,
            CallError::Failed("device removed".to_owned()),
        ] {
            assert_eq!(present_problem(&error), unexpected("present-failed"), "{error:?}");
        }
    }

    #[test]
    fn conditions_show_on_cards_and_sessions_as_the_error_table_says() {
        let all = [
            HostCondition::UnattendedOff,
            HostCondition::InputPermissionMissing,
            HostCondition::LockedUnviewable,
        ];
        assert_eq!(card_problem(&all), Some(Problem::LockedUnviewable));
        assert_eq!(
            session_notice(&all),
            Some(Problem::PermissionMissing(PermissionKind::Input))
        );
        assert_eq!(card_problem(&[HostCondition::InputPermissionMissing]), None);
        assert_eq!(session_notice(&[HostCondition::ConsentRequired]), None);
        assert_eq!(
            card_problem(&[HostCondition::ScreenPermissionMissing]),
            Some(Problem::PermissionMissing(PermissionKind::Screen))
        );
    }
}
