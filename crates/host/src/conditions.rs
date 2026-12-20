use std::collections::BTreeSet;

use openremote_media::{HostCondition, PermissionKind, SystemState};
use openremote_proto::ipc::{Readiness, SetupStep};

pub(crate) fn conditions(state: &SystemState) -> Vec<HostCondition> {
    let mut all: BTreeSet<HostCondition> = state.conditions.iter().copied().collect();
    all.extend(state.missing_permissions.iter().map(|&kind| missing(kind)));
    all.into_iter().collect()
}

pub(crate) fn input_allowed(conditions: &[HostCondition]) -> bool {
    !conditions.contains(&HostCondition::InputPermissionMissing)
}

pub(crate) fn pending_steps(conditions: &[HostCondition]) -> Vec<SetupStep> {
    conditions
        .iter()
        .filter_map(|&condition| step(condition))
        .collect()
}

pub(crate) fn readiness(listening: bool, encoders: bool, steps: &[SetupStep]) -> Readiness {
    if !listening {
        Readiness::WaitingForTailnet
    } else if !encoders {
        Readiness::Unsupported
    } else if steps.iter().any(|&step| step != SetupStep::InputPermission) {
        Readiness::NeedsSetup
    } else if steps.contains(&SetupStep::InputPermission) {
        Readiness::ViewOnly
    } else {
        Readiness::Ready
    }
}

const fn missing(kind: PermissionKind) -> HostCondition {
    match kind {
        PermissionKind::Screen => HostCondition::ScreenPermissionMissing,
        PermissionKind::Input => HostCondition::InputPermissionMissing,
    }
}

const fn step(condition: HostCondition) -> Option<SetupStep> {
    match condition {
        HostCondition::ScreenPermissionMissing => Some(SetupStep::ScreenPermission),
        HostCondition::InputPermissionMissing => Some(SetupStep::InputPermission),
        HostCondition::ConsentRequired => Some(SetupStep::PortalConsent),
        HostCondition::UnattendedOff => Some(SetupStep::TailscaleUnattended),
        HostCondition::LockedUnviewable => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(conditions: &[HostCondition], missing: &[PermissionKind]) -> SystemState {
        SystemState {
            conditions: conditions.to_vec(),
            missing_permissions: missing.to_vec(),
            secure_desktop: false,
        }
    }

    #[test]
    fn missing_permissions_become_conditions_without_duplicates() {
        let state = state(
            &[
                HostCondition::LockedUnviewable,
                HostCondition::InputPermissionMissing,
            ],
            &[PermissionKind::Input, PermissionKind::Screen],
        );
        assert_eq!(
            conditions(&state),
            [
                HostCondition::ScreenPermissionMissing,
                HostCondition::InputPermissionMissing,
                HostCondition::LockedUnviewable
            ]
        );
    }

    #[test]
    fn only_a_missing_input_permission_takes_away_control() {
        assert!(input_allowed(&[HostCondition::LockedUnviewable]));
        assert!(!input_allowed(&[HostCondition::InputPermissionMissing]));
    }

    #[test]
    fn each_condition_maps_to_the_setup_step_that_fixes_it() {
        let all = [
            HostCondition::ScreenPermissionMissing,
            HostCondition::InputPermissionMissing,
            HostCondition::LockedUnviewable,
            HostCondition::ConsentRequired,
            HostCondition::UnattendedOff,
        ];
        assert_eq!(
            pending_steps(&all),
            [
                SetupStep::ScreenPermission,
                SetupStep::InputPermission,
                SetupStep::PortalConsent,
                SetupStep::TailscaleUnattended
            ]
        );
    }

    #[test]
    fn readiness_follows_tailnet_then_encoders_then_blocking_steps_then_input() {
        let cases = [
            (false, true, vec![], Readiness::WaitingForTailnet),
            (true, false, vec![], Readiness::Unsupported),
            (
                true,
                true,
                vec![SetupStep::ScreenPermission],
                Readiness::NeedsSetup,
            ),
            (
                true,
                true,
                vec![SetupStep::InputPermission, SetupStep::PortalConsent],
                Readiness::NeedsSetup,
            ),
            (true, true, vec![SetupStep::InputPermission], Readiness::ViewOnly),
            (true, true, vec![], Readiness::Ready),
        ];
        for (listening, encoders, steps, expected) in cases {
            assert_eq!(readiness(listening, encoders, &steps), expected, "{steps:?}");
        }
    }
}
