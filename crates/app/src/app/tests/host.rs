use std::io;
use std::time::Duration;

use bytes::Bytes;
use openremote_proto::ipc::{
    self, Backend, FailedReason, HostStatus, Readiness, SetupStep, app_message, hostd_message,
};

use super::*;
use crate::app::RETRY_US;
use crate::error::HostControlError;
use crate::surroundings::Surroundings;

fn host() -> Run {
    started(env(true, true), Stored::default()).0
}

fn status(enabled: bool, pending: &[SetupStep]) -> HostStatus {
    HostStatus {
        enabled,
        backend: Backend::Macos.into(),
        readiness: Readiness::NeedsSetup.into(),
        pending_steps: pending.iter().map(|&step| step.into()).collect(),
        ..HostStatus::default()
    }
}

fn request(key: u8) -> ipc::ApprovalRequest {
    ipc::ApprovalRequest {
        key_sha256: Bytes::from(vec![key; 32]),
        device_name: "iPad".to_owned(),
        user_name: "Alice".to_owned(),
        device_os: wire::Os::Ipados.into(),
        code: "123456".to_owned(),
    }
}

fn steps(run: &Run) -> Vec<(i32, bool)> {
    state(run)
        .setup
        .unwrap()
        .steps
        .into_iter()
        .map(|item| (item.step, item.done))
        .collect()
}

#[test]
fn the_host_is_connected_at_start_and_again_five_seconds_after_it_goes_away() {
    let (mut run, actions) = started(env(true, true), Stored::default());
    assert!(actions.contains(&Action::ConnectHost));
    run.feed(Event::HostGone(Some(HostControlError::Unreachable(
        io::Error::from(io::ErrorKind::NotFound),
    ))));
    assert_eq!(state(&run).problem, None);
    let early = timed(run.advance(Duration::from_micros(RETRY_US - 1)));
    assert!(!early.contains(&Action::ConnectHost));
    assert!(timed(run.advance(Duration::from_micros(1))).contains(&Action::ConnectHost));
    run.feed(Event::HostConnected);
    assert!(!timed(run.advance(Duration::from_secs(60))).contains(&Action::ConnectHost));
}

#[test]
fn a_host_that_cannot_start_twice_is_shown_and_not_retried() {
    let mut run = host();
    run.feed(Event::HostGone(Some(HostControlError::AlreadyStarted)));
    assert_eq!(
        problem_of(state(&run).problem.as_ref()),
        Some(ui::problem::Problem::Unexpected(
            "host-already-started".to_owned()
        ))
    );
    assert!(!timed(run.advance(Duration::from_secs(60))).contains(&Action::ConnectHost));
}

#[test]
fn host_status_shows_with_its_setup_steps() {
    let mut run = host();
    assert_eq!(state(&run).setup, None);
    let given = status(true, &[SetupStep::InputPermission]);
    run.feed(Event::HostStatus(Box::new(given.clone())));
    let shown = state(&run);
    assert_eq!(shown.host, Some(given));
    assert_eq!(
        steps(&run),
        [
            (SetupStep::ScreenPermission.into(), true),
            (SetupStep::InputPermission.into(), false),
        ]
    );
}

#[test]
fn the_input_step_is_worded_for_the_permission_this_macos_has() {
    let mut run = host();
    let given = status(true, &[SetupStep::InputPermission]);
    run.feed(Event::HostStatus(Box::new(given)));
    run.feed(Event::Surveyed(Surroundings {
        os_version: (27, 3),
        ..Surroundings::default()
    }));
    let input = shown(&run).setup.unwrap().steps.remove(1);
    assert_eq!(input.title, "System & App Protection Override");
    assert_eq!(input.input_access(), ui::InputAccess::Unspecified);
}

#[test]
fn a_step_the_person_marks_stays_done() {
    let mut run = host();
    let given = status(true, &[SetupStep::RemoteDesktopPermission]);
    run.feed(Event::HostStatus(Box::new(given)));
    assert_eq!(steps(&run)[2], (SetupStep::RemoteDesktopPermission.into(), false));
    send(
        &mut run,
        ui::intent::Intent::MarkSetupStepDone(SetupStep::RemoteDesktopPermission.into()),
    );
    assert_eq!(steps(&run)[2], (SetupStep::RemoteDesktopPermission.into(), true));
}

#[test]
fn the_setup_steps_leave_when_hosting_is_turned_off_and_return_when_it_is_on() {
    let mut run = host();
    let pending = [SetupStep::InputPermission];
    run.feed(Event::HostStatus(Box::new(status(true, &pending))));
    assert_eq!(steps(&run).len(), 2);
    run.feed(Event::HostStatus(Box::new(status(false, &pending))));
    assert_eq!(steps(&run), []);
    run.feed(Event::HostStatus(Box::new(status(true, &pending))));
    assert_eq!(steps(&run).len(), 2);
}

#[test]
fn the_host_indicator_lights_up_while_a_device_is_connected_and_goes_dark_after() {
    let mut run = host();
    let indicator = |run: &Run| shown(run).hosting.map(|hosting| hosting.indicator());
    assert_eq!(indicator(&run), None);
    run.feed(Event::HostStatus(Box::new(status(true, &[]))));
    assert_eq!(indicator(&run), Some(ui::HostIndicator::Idle));
    let visited = HostStatus {
        current: Some(ipc::CurrentSession {
            device_name: "iPad".to_owned(),
            user_name: "Alice".to_owned(),
            role: wire::Role::View.into(),
            ..ipc::CurrentSession::default()
        }),
        ..status(true, &[])
    };
    run.feed(Event::HostStatus(Box::new(visited)));
    assert_eq!(indicator(&run), Some(ui::HostIndicator::Connected));
    assert_eq!(shown(&run).host.and_then(|host| host.current), None);
    run.feed(Event::HostStatus(Box::new(status(true, &[]))));
    assert_eq!(indicator(&run), Some(ui::HostIndicator::Idle));
}

#[test]
fn the_first_run_question_shows_until_it_is_answered() {
    let mut run = host();
    run.feed(Event::HostStatus(Box::new(status(false, &[]))));
    assert!(state(&run).setup.unwrap().ask_hosting);
    send(&mut run, ui::intent::Intent::AnswerHostQuestion(false));
    assert!(!state(&run).setup.unwrap().ask_hosting);
    assert_eq!(state(&run).setup.unwrap().steps, Vec::new());
}

#[test]
fn each_new_approval_request_is_announced_once() {
    let mut run = host();
    let with = |keys: &[u8]| HostStatus {
        approval_requests: keys.iter().map(|&key| request(key)).collect(),
        ..status(true, &[])
    };
    let first = run.feed(Event::HostStatus(Box::new(with(&[1]))));
    assert_eq!(
        notices(&first),
        [announced(ui::notice::Notice::ApprovalRequested(request(1)))]
    );
    let again = run.feed(Event::HostStatus(Box::new(with(&[1, 2]))));
    assert_eq!(
        notices(&again),
        [announced(ui::notice::Notice::ApprovalRequested(request(2)))]
    );
    run.feed(Event::HostStatus(Box::new(with(&[]))));
    let returned = run.feed(Event::HostStatus(Box::new(with(&[1]))));
    assert_eq!(
        notices(&returned),
        [announced(ui::notice::Notice::ApprovalRequested(request(1)))]
    );
}

#[test]
fn an_approval_notice_reaches_the_shell_urgent_with_worded_buttons_that_decide_it() {
    let mut run = host();
    let actions = run.feed(Event::HostStatus(Box::new(HostStatus {
        approval_requests: vec![request(1)],
        ..status(true, &[])
    })));
    let shown = notices(&actions);
    assert_eq!(shown.len(), 1);
    let notice = &shown[0];
    assert!(notice.urgent && notice.notice.is_none() && !notice.title.is_empty());
    let decide = |approve| ui::Intent {
        intent: Some(ui::intent::Intent::DecideApproval(ui::DecideApproval {
            key_sha256: request(1).key_sha256,
            approve,
        })),
    };
    let buttons: Vec<(&str, &str, Option<&ui::Intent>)> = notice
        .actions
        .iter()
        .map(|action| (action.label.as_str(), action.text.as_str(), action.send.as_ref()))
        .collect();
    assert_eq!(
        buttons,
        [
            ("", "Approve", Some(&decide(true))),
            ("", "Deny", Some(&decide(false))),
        ]
    );
}

#[test]
fn a_failed_host_request_shows_until_the_next_one_succeeds() {
    let mut run = host();
    let refused = hostd_message::Msg::Failed(ipc::Failed {
        reason: FailedReason::NotConsoleSession.into(),
        detail: String::new(),
    });
    run.feed(Event::HostReply(Box::new(Ok(refused))));
    let shown = state(&run).problem;
    assert_eq!(
        problem_of(shown.as_ref()),
        Some(ui::problem::Problem::HostNotManageable(()))
    );
    assert_eq!(
        remedy_of(shown.as_ref()),
        Some(sends(ui::intent::Intent::OpenHelp(
            "problem.host_not_manageable".to_owned()
        )))
    );
    let fresh = status(true, &[]);
    run.feed(Event::HostReply(Box::new(Ok(hostd_message::Msg::Status(
        fresh.clone(),
    )))));
    assert_eq!(state(&run).problem, None);
    assert_eq!(state(&run).host, Some(fresh));
    let not_found = hostd_message::Msg::Failed(ipc::Failed {
        reason: FailedReason::NotFound.into(),
        detail: String::new(),
    });
    run.feed(Event::HostReply(Box::new(Ok(not_found))));
    assert_eq!(state(&run).problem, None);
}

#[test]
fn becoming_active_again_asks_the_host_for_its_status() {
    let mut run = host();
    show_home(&mut run, true, true);
    show_home(&mut run, true, false);
    let back = show_home(&mut run, true, true);
    assert!(back.contains(&Action::HostRequest(app_message::Msg::Subscribe(
        ipc::Subscribe {}
    ))));
}

#[test]
fn losing_the_host_clears_its_status_and_setup() {
    let mut run = host();
    run.feed(Event::HostStatus(Box::new(status(true, &[]))));
    run.feed(Event::HostGone(None));
    assert_eq!(state(&run).host, None);
    assert_eq!(state(&run).setup, None);
}

#[test]
fn a_start_failure_or_a_core_failure_shows_as_unexpected_with_its_id() {
    let mut run = Harness::new(
        App::new(env(true, false), Stored::default()),
        FakeClock::default(),
        |_| Event::Timer,
    );
    run.feed(Event::Start {
        failure: Some("device-identity".to_owned()),
    });
    tailnet(&mut run, Vec::new());
    let shown = state(&run).problem;
    assert_eq!(
        problem_of(shown.as_ref()),
        Some(ui::problem::Problem::Unexpected("device-identity".to_owned()))
    );
    assert_eq!(
        remedy_of(shown.as_ref()),
        Some(sends(ui::intent::Intent::CopyDiagnostics(())))
    );
    run.feed(Event::Failed("core-panic".to_owned()));
    assert_eq!(
        problem_of(state(&run).problem.as_ref()),
        Some(ui::problem::Problem::Unexpected("core-panic".to_owned()))
    );
}
