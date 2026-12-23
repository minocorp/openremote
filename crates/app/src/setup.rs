use openremote_proto::ipc::{Backend, HostStatus, SetupStep};
use openremote_proto::ui;

use crate::remedy::intent;

pub(crate) fn setup(
    host: &HostStatus,
    answered: bool,
    input: ui::InputAccess,
    marked: impl Fn(SetupStep) -> bool,
) -> ui::Setup {
    let steps = if host.enabled {
        items(host, input, &marked)
    } else {
        Vec::new()
    };
    ui::Setup {
        ask_hosting: !answered && !host.enabled,
        steps,
    }
}

fn steps_for(backend: Backend) -> &'static [SetupStep] {
    match backend {
        Backend::Macos => &[SetupStep::ScreenPermission, SetupStep::InputPermission],
        Backend::Windows => &[SetupStep::Service, SetupStep::TailscaleUnattended],
        Backend::LinuxPortal => &[SetupStep::PortalConsent],
        Backend::LinuxSystem => &[SetupStep::VirtualMonitor],
        Backend::LinuxWlroots | Backend::LinuxX11 | Backend::Unspecified => &[],
    }
}

fn items(
    host: &HostStatus,
    input: ui::InputAccess,
    marked: &impl Fn(SetupStep) -> bool,
) -> Vec<ui::SetupItem> {
    let pending: Vec<SetupStep> = host
        .pending_steps
        .iter()
        .filter_map(|&step| SetupStep::try_from(step).ok())
        .filter(|&step| step != SetupStep::Unspecified)
        .collect();
    let backend = Backend::try_from(host.backend).unwrap_or(Backend::Unspecified);
    let mut steps = steps_for(backend).to_vec();
    for &step in &pending {
        if !steps.contains(&step) {
            steps.push(step);
        }
    }
    steps
        .into_iter()
        .map(|step| item(step, input, pending.contains(&step), marked(step)))
        .collect()
}

fn item(step: SetupStep, input: ui::InputAccess, pending: bool, marked: bool) -> ui::SetupItem {
    let input_access = if step == SetupStep::InputPermission {
        input
    } else {
        ui::InputAccess::Unspecified
    };
    let done = if step == SetupStep::RemoteDesktopPermission {
        marked
    } else {
        !pending
    };
    ui::SetupItem {
        step: step.into(),
        done,
        warning: !done && step == SetupStep::InputPermission,
        action: Some(intent(action(step))),
        input_access: input_access.into(),
        ..ui::SetupItem::default()
    }
}

fn action(step: SetupStep) -> ui::intent::Intent {
    match step {
        SetupStep::RemoteDesktopPermission => ui::intent::Intent::MarkSetupStepDone(step.into()),
        SetupStep::TailscaleUnattended => {
            ui::intent::Intent::OpenHelp("setup_step.tailscale_unattended".to_owned())
        }
        _ => ui::intent::Intent::RunSetupStep(step.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(host: &HostStatus, answered: bool, marked: impl Fn(SetupStep) -> bool) -> ui::Setup {
        super::setup(host, answered, ui::InputAccess::Unspecified, marked)
    }

    fn host(backend: Backend, enabled: bool, pending: &[SetupStep]) -> HostStatus {
        HostStatus {
            enabled,
            backend: backend.into(),
            pending_steps: pending.iter().map(|&step| step.into()).collect(),
            ..HostStatus::default()
        }
    }

    fn summary(setup: &ui::Setup) -> Vec<(SetupStep, bool, bool)> {
        setup
            .steps
            .iter()
            .map(|item| (SetupStep::try_from(item.step).unwrap(), item.done, item.warning))
            .collect()
    }

    fn action_of(setup: &ui::Setup, step: SetupStep) -> ui::intent::Intent {
        setup
            .steps
            .iter()
            .find(|item| item.step == i32::from(step))
            .and_then(|item| item.action.clone())
            .and_then(|action| action.intent)
            .unwrap()
    }

    #[test]
    fn the_first_run_question_shows_until_answered_or_hosting_is_on() {
        let off = host(Backend::Macos, false, &[]);
        let on = host(Backend::Macos, true, &[]);
        assert!(setup(&off, false, |_| false).ask_hosting);
        assert!(!setup(&off, true, |_| false).ask_hosting);
        assert!(!setup(&on, false, |_| false).ask_hosting);
    }

    #[test]
    fn hosting_off_has_no_steps() {
        assert_eq!(
            setup(&host(Backend::Macos, false, &[]), true, |_| false).steps,
            Vec::new()
        );
    }

    #[test]
    fn each_backend_lists_its_own_steps() {
        let cases: [(Backend, &[SetupStep]); 6] = [
            (
                Backend::Macos,
                &[SetupStep::ScreenPermission, SetupStep::InputPermission],
            ),
            (
                Backend::Windows,
                &[SetupStep::Service, SetupStep::TailscaleUnattended],
            ),
            (Backend::LinuxPortal, &[SetupStep::PortalConsent]),
            (Backend::LinuxSystem, &[SetupStep::VirtualMonitor]),
            (Backend::LinuxWlroots, &[]),
            (Backend::LinuxX11, &[]),
        ];
        for (backend, expected) in cases {
            let listed: Vec<SetupStep> = summary(&setup(&host(backend, true, &[]), true, |_| true))
                .into_iter()
                .map(|(step, _, _)| step)
                .collect();
            assert_eq!(listed, expected, "{backend:?}");
        }
    }

    #[test]
    fn pending_steps_are_not_done_and_a_missing_input_permission_warns_first() {
        let status = host(Backend::Macos, true, &[SetupStep::InputPermission]);
        assert_eq!(
            summary(&setup(&status, true, |_| true)),
            [
                (SetupStep::ScreenPermission, true, false),
                (SetupStep::InputPermission, false, true),
            ]
        );
    }

    #[test]
    fn remote_desktop_is_done_only_after_the_person_says_so() {
        let reported = host(Backend::Macos, true, &[SetupStep::RemoteDesktopPermission]);
        let before = summary(&setup(&reported, true, |_| false));
        assert_eq!(before[2], (SetupStep::RemoteDesktopPermission, false, false));
        let marked = summary(&setup(&reported, true, |step| {
            step == SetupStep::RemoteDesktopPermission
        }));
        assert_eq!(marked[2], (SetupStep::RemoteDesktopPermission, true, false));
    }

    #[test]
    fn only_the_input_step_says_how_much_control_was_given() {
        let status = host(Backend::Macos, true, &[SetupStep::InputPermission]);
        let limited = super::setup(&status, true, ui::InputAccess::OverrideLimited, |_| false);
        let given: Vec<ui::InputAccess> = limited.steps.iter().map(ui::SetupItem::input_access).collect();
        assert_eq!(
            given,
            [ui::InputAccess::Unspecified, ui::InputAccess::OverrideLimited]
        );
    }

    #[test]
    fn a_pending_step_outside_the_backend_list_is_still_shown() {
        let status = host(Backend::LinuxWlroots, true, &[SetupStep::TailscaleUnattended]);
        assert_eq!(
            summary(&setup(&status, true, |_| false)),
            [(SetupStep::TailscaleUnattended, false, false)]
        );
    }

    #[test]
    fn each_step_button_sends_the_intent_that_can_finish_it() {
        let status = host(Backend::Windows, true, &[]);
        let windows = setup(&status, true, |_| false);
        assert_eq!(
            action_of(&windows, SetupStep::Service),
            ui::intent::Intent::RunSetupStep(SetupStep::Service.into())
        );
        assert_eq!(
            action_of(&windows, SetupStep::TailscaleUnattended),
            ui::intent::Intent::OpenHelp("setup_step.tailscale_unattended".to_owned())
        );
        let reported = host(Backend::Macos, true, &[SetupStep::RemoteDesktopPermission]);
        let mac = setup(&reported, true, |_| false);
        assert_eq!(
            action_of(&mac, SetupStep::RemoteDesktopPermission),
            ui::intent::Intent::MarkSetupStepDone(SetupStep::RemoteDesktopPermission.into())
        );
        assert_eq!(
            action_of(&mac, SetupStep::ScreenPermission),
            ui::intent::Intent::RunSetupStep(SetupStep::ScreenPermission.into())
        );
    }
}
