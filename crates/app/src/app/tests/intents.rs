use std::path::PathBuf;

use bytes::Bytes;
use openremote_media::ClipboardData;
use openremote_proto::ipc::{self, SetupStep, app_message};
use openremote_viewer::{KeyboardPrefs, Phase, ProbeOutcome, Problem};

use super::*;
use crate::fixtures::peer;
use crate::surroundings::Surroundings;

type MakeIntent = fn(u64) -> ui::intent::Intent;

fn mini() -> PeerStatus {
    peer(MINI, "Mac mini", 2)
}

fn streaming() -> (Run, u64) {
    let (mut run, _) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    let id = connect(&mut run, MINI);
    session(&mut run, id, Update::Phase(Phase::Streaming));
    (run, id)
}

fn host_requests(actions: &[Action]) -> Vec<app_message::Msg> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::HostRequest(request) => Some(request.clone()),
            _ => None,
        })
        .collect()
}

fn saved_settings(actions: &[Action]) -> Vec<crate::settings::ViewerSettings> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::SaveSettings(settings) => Some((**settings).clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn session_intents_become_commands_for_that_session() {
    use ui::intent::Intent;
    let table: Vec<(MakeIntent, Command)> = vec![
        (Intent::CancelConnect, Command::Cancel),
        (Intent::TakeOver, Command::TakeOver),
        (Intent::Disconnect, Command::Disconnect),
        (Intent::SendCtrlAltDel, Command::SendCtrlAltDel),
        (
            |session| Intent::SwitchDisplay(ui::SwitchDisplay { session, display: 2 }),
            Command::SwitchDisplay(2),
        ),
        (
            |session| Intent::SetFollowWindow(ui::SessionFlag { session, on: true }),
            Command::SetFollowWindow(true),
        ),
        (
            |session| Intent::SetSeparateDisplay(ui::SessionFlag { session, on: false }),
            Command::SetSeparateDisplay(false),
        ),
        (
            |session| {
                Intent::SendFiles(ui::SendFiles {
                    session,
                    paths: vec!["/Users/alice/a.txt".to_owned()],
                })
            },
            Command::SendFiles(vec![PathBuf::from("/Users/alice/a.txt")]),
        ),
        (
            |session| {
                Intent::ReceiveFiles(ui::ReceiveFiles {
                    session,
                    folder: "/Users/alice/Downloads".to_owned(),
                })
            },
            Command::ReceiveFiles(PathBuf::from("/Users/alice/Downloads")),
        ),
    ];
    for (make, command) in table {
        let (mut run, id) = streaming();
        assert_eq!(commands(&send(&mut run, make(id))), [(id, command.clone())]);
        assert_eq!(commands(&send(&mut run, make(id + 100))), [], "{command:?}");
    }
}

#[test]
fn pasting_sends_text_html_and_images_and_skips_what_cannot_be_pasted() {
    let (mut run, id) = streaming();
    let item = |format: wire::ClipboardFormat, data: &'static [u8]| ui::PasteItem {
        format: format.into(),
        data: Bytes::from_static(data),
    };
    let pasted = send(
        &mut run,
        ui::intent::Intent::PasteToRemote(ui::PasteToRemote {
            session: id,
            items: vec![
                item(wire::ClipboardFormat::Text, b"hello"),
                item(wire::ClipboardFormat::Html, b"<b>hello</b>"),
                item(wire::ClipboardFormat::Png, b"png"),
                item(wire::ClipboardFormat::Files, b"/Users/alice/a.txt"),
                item(wire::ClipboardFormat::Unspecified, b"?"),
            ],
        }),
    );
    assert_eq!(
        commands(&pasted),
        [(
            id,
            Command::PasteToRemote(vec![
                ClipboardData::Text("hello".to_owned()),
                ClipboardData::Html("<b>hello</b>".to_owned()),
                ClipboardData::Png(Bytes::from_static(b"png")),
            ])
        )]
    );
}

#[test]
fn keyboard_prefs_are_saved_for_the_computer_and_applied_to_its_session() {
    let (mut run, id) = streaming();
    let prefs = ui::KeyboardPrefs {
        swap_command_control: true,
        caps_lock_switches_input: true,
    };
    let actions = send(
        &mut run,
        ui::intent::Intent::SetKeyboardPrefs(ui::SetKeyboardPrefs {
            machine: MINI.to_owned(),
            prefs: Some(prefs),
        }),
    );
    let applied = KeyboardPrefs {
        swap_command_control: true,
        caps_lock_switches_input: true,
    };
    assert!(actions.iter().any(|action| matches!(
        action,
        Action::SaveHosts(hosts) if hosts.hosts[MINI].keyboard == Some(applied)
    )));
    assert_eq!(commands(&actions), [(id, Command::SetKeyboard(applied))]);
    assert_eq!(view(&run, id).unwrap().keyboard, Some(prefs));
}

#[test]
fn copying_the_grant_puts_the_policy_line_for_a_tagged_host_on_the_clipboard() {
    let mut tagged = mini();
    tagged.tags = vec!["tag:server".to_owned()];
    let (mut run, _) = home(vec![tagged], Stored::default());
    probed(&mut run, MINI, ProbeOutcome::Rejected(Problem::NotAllowed));
    let Some(ui::deny_hint::Hint::HostTagged(hint)) = state(&run).hidden_machines[0]
        .hint
        .clone()
        .and_then(|hint| hint.hint)
    else {
        panic!("tagged");
    };
    assert_eq!(
        send(&mut run, ui::intent::Intent::CopyGrant(MINI.to_owned())),
        [Action::WriteClipboard(hint.grant)]
    );
    assert_eq!(
        send(&mut run, ui::intent::Intent::CopyGrant("node-gone".to_owned())),
        []
    );
}

#[test]
fn host_intents_become_host_requests_on_a_device_that_can_host() {
    use ui::intent::Intent;
    let key = Bytes::from_static(&[1; 32]);
    let settings = ipc::HostSettings {
        require_biometric: true,
        lock_on_end: true,
    };
    let table = [
        (
            Intent::SetHostEnabled(true),
            app_message::Msg::SetEnabled(ipc::SetEnabled { enabled: true }),
        ),
        (
            Intent::RunSetupStep(SetupStep::ScreenPermission.into()),
            app_message::Msg::RunSetupStep(ipc::RunSetupStep {
                step: SetupStep::ScreenPermission.into(),
            }),
        ),
        (
            Intent::DecideApproval(ui::DecideApproval {
                key_sha256: key.clone(),
                approve: true,
            }),
            app_message::Msg::DecideApproval(ipc::DecideApproval {
                key_sha256: key.clone(),
                approve: true,
            }),
        ),
        (
            Intent::RemoveApprovedDevice(key.clone()),
            app_message::Msg::RemoveApprovedDevice(ipc::RemoveApprovedDevice { key_sha256: key }),
        ),
        (
            Intent::EndRemoteSession(()),
            app_message::Msg::EndSession(ipc::EndSession {}),
        ),
        (
            Intent::SetHostSettings(settings),
            app_message::Msg::SetHostSettings(ipc::SetHostSettings {
                settings: Some(settings),
            }),
        ),
    ];
    for (given, expected) in table {
        let (mut host, _) = started(env(true, true), Stored::default());
        assert_eq!(host_requests(&send(&mut host, given.clone())), [expected]);
        let mut plain = viewer(Stored::default());
        assert_eq!(host_requests(&send(&mut plain, given)), []);
    }
}

#[test]
fn turning_hosting_on_or_off_also_answers_the_first_run_question() {
    let (mut run, _) = started(env(true, true), Stored::default());
    let saved = saved_settings(&send(&mut run, ui::intent::Intent::SetHostEnabled(false)));
    assert!(saved[0].host_question_answered);
    assert_eq!(
        saved_settings(&send(&mut run, ui::intent::Intent::SetHostEnabled(true))),
        []
    );
}

#[test]
fn answering_the_host_question_is_saved_and_yes_also_turns_hosting_on() {
    let (mut run, _) = started(env(true, true), Stored::default());
    let no = send(&mut run, ui::intent::Intent::AnswerHostQuestion(false));
    assert!(saved_settings(&no)[0].host_question_answered);
    assert_eq!(host_requests(&no), []);
    let yes = send(&mut run, ui::intent::Intent::AnswerHostQuestion(true));
    assert_eq!(
        host_requests(&yes),
        [app_message::Msg::SetEnabled(ipc::SetEnabled { enabled: true })]
    );
}

#[test]
fn marking_a_setup_step_done_is_saved_once() {
    let mut run = viewer(Stored::default());
    let step = SetupStep::RemoteDesktopPermission;
    let first = saved_settings(&send(
        &mut run,
        ui::intent::Intent::MarkSetupStepDone(step.into()),
    ));
    assert!(first[0].marked(step));
    assert_eq!(
        saved_settings(&send(
            &mut run,
            ui::intent::Intent::MarkSetupStepDone(step.into())
        )),
        []
    );
    assert_eq!(
        saved_settings(&send(&mut run, ui::intent::Intent::MarkSetupStepDone(0))),
        []
    );
}

#[test]
fn settings_are_saved_and_data_saver_reaches_every_live_session() {
    let (mut run, id) = streaming();
    let actions = send(
        &mut run,
        ui::intent::Intent::SetSettings(ui::Settings {
            save_last_screen: true,
            data_saver: true,
            check_for_updates: true,
        }),
    );
    assert!(saved_settings(&actions)[0].data_saver);
    assert_eq!(commands(&actions), [(id, Command::SetDataSaver(true))]);
    assert_eq!(
        state(&run).settings,
        Some(ui::Settings {
            save_last_screen: true,
            data_saver: true,
            check_for_updates: true,
        })
    );
    let same = send(
        &mut run,
        ui::intent::Intent::SetSettings(ui::Settings {
            save_last_screen: true,
            data_saver: true,
            check_for_updates: true,
        }),
    );
    assert_eq!(saved_settings(&same), []);
}

#[test]
fn turning_off_update_checks_is_saved_and_reaches_no_session() {
    let (mut run, _) = streaming();
    let off = ui::Settings {
        save_last_screen: true,
        data_saver: false,
        check_for_updates: false,
    };
    let actions = send(&mut run, ui::intent::Intent::SetSettings(off));
    assert!(!saved_settings(&actions)[0].check_for_updates);
    assert_eq!(commands(&actions), []);
    assert_eq!(state(&run).settings, Some(off));
}

#[test]
fn a_new_session_starts_with_data_saver_when_it_is_on() {
    let mut stored = known(&[(MINI, "Mac mini")]);
    stored.settings.data_saver = true;
    let (mut run, _) = home(vec![mini()], stored);
    let actions = send(&mut run, ui::intent::Intent::Connect(MINI.to_owned()));
    let id = opened(&actions)[0];
    assert!(commands(&actions).contains(&(id, Command::SetDataSaver(true))));
}

#[test]
fn showing_home_or_bringing_the_app_forward_asks_for_fresh_words() {
    let mut run = viewer(Stored::default());
    let mut rewords = |home_visible: bool, app_active: bool| {
        show_home(&mut run, home_visible, app_active)
            .iter()
            .filter(|action| **action == Action::Reword)
            .count()
    };
    assert_eq!(rewords(true, false), 1);
    assert_eq!(rewords(true, true), 1);
    assert_eq!(rewords(true, true), 0);
    assert_eq!(rewords(false, false), 0);
    assert_eq!(rewords(true, true), 1);
}

#[test]
fn retrying_discovery_reads_the_tailnet_and_probes_at_once() {
    let (mut run, _) = home(vec![mini()], Stored::default());
    probed(&mut run, MINI, ProbeOutcome::Unreachable);
    let actions = send(&mut run, ui::intent::Intent::RetryDiscovery(()));
    assert!(actions.contains(&Action::RefreshTailnet));
    assert_eq!(probes(&actions), [MINI]);
}

#[test]
fn copying_diagnostics_hands_the_driver_a_report_of_this_moment() {
    let (mut run, id) = streaming();
    let actions = send(&mut run, ui::intent::Intent::CopyDiagnostics(()));
    let [Action::CopyDiagnostics(report)] = &actions[..] else {
        panic!("{actions:?}");
    };
    assert_eq!(report.app_version, "1.0.0");
    assert_eq!(report.os, wire::Os::Macos);
    assert_eq!(report.tailnet, ui::TailnetStatus::Ready);
    assert_eq!(report.machines, 1);
    assert_eq!(
        report.sessions,
        [(id, "streaming", Some(openremote_tailnet::Route::Direct))]
    );
    assert_eq!(report.host, None);
}

fn help(run: &mut Run, key: &str) -> Vec<Action> {
    send(run, ui::intent::Intent::OpenHelp(key.to_owned()))
}

#[test]
fn help_opens_a_guide_until_it_is_closed_and_odd_keys_open_nothing() {
    let mut run = viewer(Stored::default());
    assert_eq!(help(&mut run, "../../secret"), []);
    assert_eq!(state(&run).guide, None);

    help(&mut run, "problem.host_disabled");
    let guide = shown(&run).guide.unwrap();
    assert_eq!(guide.key, "problem.host_disabled");
    assert_eq!(guide.title, "Turn On Remote Access");
    assert_eq!(guide.steps.len(), 2);

    send(&mut run, ui::intent::Intent::CloseGuide(()));
    assert_eq!(state(&run).guide, None);
}

#[test]
fn a_tailscale_that_is_off_opens_the_app_that_was_found() {
    let app = "file:///Applications/Tailscale.app/".to_owned();
    let mut run = viewer(Stored::default());
    run.feed(Event::Surveyed(Surroundings {
        tailscale_app_url: Some(app.clone()),
        ..Surroundings::default()
    }));
    assert_eq!(
        help(&mut run, "problem.tailscale_stopped"),
        [Action::OpenUrl(app)]
    );
    assert_eq!(state(&run).guide, None);
}

#[test]
fn becoming_active_looks_at_the_surroundings_again() {
    let surveying = Env {
        surveys: true,
        ..env(true, false)
    };
    let (mut run, first) = started(surveying, Stored::default());
    assert!(first.contains(&Action::Survey));
    assert!(show_home(&mut run, true, true).contains(&Action::Survey));
    assert!(!show_home(&mut run, false, true).contains(&Action::Survey));
}

#[test]
fn an_empty_intent_does_nothing() {
    let mut run = viewer(Stored::default());
    run.advance(std::time::Duration::from_secs(1));
    assert_eq!(run.feed(Event::Intent(ui::Intent::default())), []);
}
