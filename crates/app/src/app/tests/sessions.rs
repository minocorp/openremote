use std::time::Duration;

use bytes::Bytes;
use openremote_auth::Fingerprint;
use openremote_media::{PermissionKind, Role};
use openremote_tailnet::Route;
use openremote_viewer::{
    CursorUpdate, EndCause, LatencySplit, Phase, Problem, StatsSample, SurfacePoint, TransferProgress,
};

use super::*;
use crate::app::PRECONNECT_DWELL_US;
use crate::fixtures::peer;

fn mini() -> PeerStatus {
    peer(MINI, "Mac mini", 2)
}

fn ready() -> Run {
    home(vec![mini()], known(&[(MINI, "Mac mini")])).0
}

fn focus(run: &mut Run, node: &str) -> Vec<Action> {
    send(run, ui::intent::Intent::FocusMachine(node.to_owned()))
}

fn ended(reason: wire::EndReason, by_device: &str) -> Update {
    Update::Phase(Phase::Ended(EndCause::Reason {
        reason,
        by_device: by_device.to_owned(),
    }))
}

fn streaming(run: &mut Run) -> u64 {
    let id = connect(run, MINI);
    session(run, id, Update::Phase(Phase::Streaming));
    id
}

fn ending(run: &Run) -> ui::EndCause {
    card(run, MINI)
        .ending
        .and_then(|ending| ending.cause)
        .unwrap_or_default()
}

#[test]
fn resting_on_a_card_for_150_ms_preconnects_it() {
    let mut run = ready();
    assert_eq!(opened(&focus(&mut run, MINI)), Vec::<u64>::new());
    let early = timed(run.advance(Duration::from_micros(PRECONNECT_DWELL_US - 1)));
    assert_eq!(opened(&early), Vec::<u64>::new());
    let due = run.advance(Duration::from_micros(1));
    let at_dwell: Vec<Action> = due
        .into_iter()
        .filter(|(at, _)| *at == PRECONNECT_DWELL_US)
        .map(|(_, action)| action)
        .collect();
    let [id] = opened(&at_dwell)[..] else {
        panic!("one session");
    };
    assert!(at_dwell.iter().any(|action| matches!(
        action,
        Action::OpenSession { record, address, .. }
            if record.node_id == MINI && *address == "100.64.0.2:41900".parse().unwrap()
    )));
    assert!(commands(&at_dwell).contains(&(id, Command::Preconnect)));
    assert_eq!(view(&run, id), None);
}

#[test]
fn moving_on_within_150_ms_preconnects_nothing() {
    let mut run = ready();
    focus(&mut run, MINI);
    run.advance(Duration::from_millis(100));
    focus(&mut run, "");
    assert_eq!(
        opened(&timed(run.advance(Duration::from_secs(1)))),
        Vec::<u64>::new()
    );
}

#[test]
fn leaving_a_preconnected_card_lets_the_connection_linger_in_the_session() {
    let mut run = ready();
    focus(&mut run, MINI);
    let id = opened(&timed(run.advance(Duration::from_millis(150))))[0];
    assert_eq!(commands(&focus(&mut run, "")), [(id, Command::FocusLeft)]);
}

#[test]
fn with_only_one_computer_the_app_preconnects_it_so_return_connects() {
    let (_, actions) = settle(viewer(known(&[(MINI, "Mac mini")])), vec![mini()], true);
    let [id] = opened(&actions)[..] else {
        panic!("one session");
    };
    assert!(commands(&actions).contains(&(id, Command::Preconnect)));
}

#[test]
fn with_two_computers_or_none_pressable_nothing_is_preconnected_on_its_own() {
    let two = known(&[(MINI, "Mac mini"), ("node-pc", "Desk PC")]);
    let (_, actions) = settle(viewer(two), vec![mini(), peer("node-pc", "Desk PC", 3)], true);
    assert_eq!(opened(&actions), Vec::<u64>::new());
    let (_, actions) = settle(viewer(known(&[(MINI, "Mac mini")])), Vec::new(), true);
    assert_eq!(opened(&actions), Vec::<u64>::new());
}

#[test]
fn connecting_starts_a_session_and_makes_the_computer_most_recent() {
    let mut run = ready();
    let actions = send(&mut run, ui::intent::Intent::Connect(MINI.to_owned()));
    let [id] = opened(&actions)[..] else {
        panic!("one session");
    };
    assert!(commands(&actions).contains(&(id, Command::Start { view_only: false })));
    assert!(actions.iter().any(|action| matches!(
        action,
        Action::SaveSettings(settings) if settings.recent == [MINI]
    )));
    let mut viewer = ready();
    let viewing = send(&mut viewer, ui::intent::Intent::ConnectViewOnly(MINI.to_owned()));
    assert!(
        commands(&viewing)
            .iter()
            .any(|(_, command)| *command == Command::Start { view_only: true })
    );
}

#[test]
fn a_session_shows_as_starting_the_moment_it_is_asked_to_start_and_a_second_press_does_nothing() {
    let mut run = ready();
    let id = connect(&mut run, MINI);
    assert_eq!(phase(&run, id), Some(ui::session_phase::Phase::Starting(())));
    assert_eq!(
        commands(&send(&mut run, ui::intent::Intent::Connect(MINI.to_owned()))),
        []
    );
}

#[test]
fn connecting_after_a_preconnect_reuses_its_session() {
    let mut run = ready();
    focus(&mut run, MINI);
    let id = opened(&timed(run.advance(Duration::from_millis(150))))[0];
    let actions = send(&mut run, ui::intent::Intent::Connect(MINI.to_owned()));
    assert_eq!(opened(&actions), Vec::<u64>::new());
    assert_eq!(started_session(&actions), Some(id));
}

#[test]
fn connecting_again_to_a_live_session_does_nothing() {
    let mut run = ready();
    streaming(&mut run);
    assert_eq!(send(&mut run, ui::intent::Intent::Connect(MINI.to_owned())), []);
}

#[test]
fn a_computer_that_is_not_on_the_tailnet_cannot_be_connected() {
    let (mut run, _) = home(Vec::new(), known(&[(MINI, "Mac mini")]));
    let actions = send(&mut run, ui::intent::Intent::Connect(MINI.to_owned()));
    assert_eq!(opened(&actions), Vec::<u64>::new());
    assert_eq!(started_session(&actions), None);
}

#[test]
fn windows_show_the_session_phases_and_hide_the_ones_before_starting() {
    use ui::session_phase::Phase as View;
    let busy = wire::Busy {
        device_name: "iPad".to_owned(),
        can_take_over: true,
        ..wire::Busy::default()
    };
    let table = [
        (Phase::Idle { problem: None }, None),
        (Phase::Preconnecting, None),
        (Phase::Ready, None),
        (Phase::Starting, Some(View::Starting(()))),
        (Phase::Authenticating, Some(View::Authenticating(()))),
        (
            Phase::AwaitingApproval {
                code: "123456".to_owned(),
            },
            Some(View::AwaitingApproval(ui::session_phase::AwaitingApproval {
                code: "123456".to_owned(),
            })),
        ),
        (
            Phase::AwaitingTakeOver { busy: busy.clone() },
            Some(View::AwaitingTakeOver(busy)),
        ),
        (Phase::Streaming, Some(View::Streaming(()))),
        (Phase::Reconnecting, Some(View::Reconnecting(()))),
    ];
    for (given, expected) in table {
        let mut run = ready();
        let id = connect(&mut run, MINI);
        session(&mut run, id, Update::Phase(given.clone()));
        assert_eq!(phase(&run, id), expected, "{given:?}");
    }
}

#[test]
fn a_session_taken_over_names_the_device_and_offers_to_view_here_again() {
    let mut run = ready();
    let id = streaming(&mut run);
    session(&mut run, id, ended(wire::EndReason::TakenOver, "iPad"));
    let cause = ending(&run);
    assert_eq!(
        cause.cause,
        Some(ui::end_cause::Cause::Reason(wire::EndReason::TakenOver.into()))
    );
    assert_eq!(cause.by_device, "iPad");
    assert_eq!(
        cause.remedy,
        Some(ui::Remedy {
            label: "end.taken_over.action".to_owned(),
            action: Some(sends(ui::intent::Intent::Connect(MINI.to_owned()))),
            ..ui::Remedy::default()
        })
    );
}

#[test]
fn a_session_ended_by_a_problem_puts_it_on_the_card_with_a_remedy_that_dismisses_it() {
    let mut run = ready();
    let id = streaming(&mut run);
    session(
        &mut run,
        id,
        Update::Phase(Phase::Ended(EndCause::Problem(Problem::ApprovalDenied))),
    );
    let cause = ending(&run);
    let Some(ui::end_cause::Cause::Problem(problem)) = cause.cause else {
        panic!("problem");
    };
    assert_eq!(problem.problem, Some(ui::problem::Problem::ApprovalDenied(())));
    assert_eq!(
        remedy_of(Some(&problem)),
        Some(sends(ui::intent::Intent::DismissSession(id)))
    );
    assert_eq!(cause.remedy, problem.remedy);
}

#[test]
fn an_ending_that_says_nothing_closes_its_window_and_leaves_the_card_bare() {
    for silent in [
        wire::EndReason::ViewerLeft,
        wire::EndReason::RoleChanged,
        wire::EndReason::Unspecified,
    ] {
        let mut run = ready();
        let id = streaming(&mut run);
        session(&mut run, id, ended(silent, ""));
        assert_eq!(view(&run, id), None, "{silent:?}");
        assert_eq!(card(&run, MINI).ending, None, "{silent:?}");
    }
}

#[test]
fn a_session_that_ends_with_words_leaves_the_window_list_and_moves_them_to_its_card() {
    let ends = [
        ended(wire::EndReason::TakenOver, "iPad"),
        Update::Phase(Phase::Ended(EndCause::Problem(Problem::ConnectionLost))),
    ];
    for end in ends {
        let (mut run, _) = home(
            vec![mini(), peer("node-pc", "Studio PC", 3)],
            known(&[(MINI, "Mac mini"), ("node-pc", "Studio PC")]),
        );
        let id = streaming(&mut run);
        session(&mut run, id, end);
        assert_eq!(view(&run, id), None);
        let shown = card(&run, MINI).ending.unwrap_or_default();
        assert!(shown.cause.is_some_and(|cause| cause.cause.is_some()));
        assert_eq!(
            shown.dismiss,
            Some(intent(ui::intent::Intent::DismissSession(id)))
        );
        assert_eq!(card(&run, "node-pc").ending, None);
    }
}

#[test]
fn the_window_list_holds_exactly_the_sessions_between_starting_and_their_end() {
    let busy = wire::Busy {
        device_name: "iPad".to_owned(),
        can_take_over: true,
        ..wire::Busy::default()
    };
    let table = [
        (Phase::Idle { problem: None }, false),
        (Phase::Preconnecting, false),
        (Phase::Ready, false),
        (Phase::Starting, true),
        (Phase::Authenticating, true),
        (
            Phase::AwaitingApproval {
                code: "123456".to_owned(),
            },
            true,
        ),
        (Phase::AwaitingTakeOver { busy }, true),
        (Phase::Streaming, true),
        (Phase::Reconnecting, true),
        (Phase::Ended(EndCause::Problem(Problem::ConnectionLost)), false),
        (
            Phase::Ended(EndCause::Reason {
                reason: wire::EndReason::HostEnded,
                by_device: String::new(),
            }),
            false,
        ),
    ];
    for (given, windowed) in table {
        let mut run = ready();
        let id = connect(&mut run, MINI);
        session(&mut run, id, Update::Phase(given.clone()));
        assert_eq!(view(&run, id).is_some(), windowed, "{given:?}");
    }
}

#[test]
fn closing_a_window_cancels_while_connecting_and_disconnects_once_the_screen_is_up() {
    let busy = wire::Busy {
        device_name: "iPad".to_owned(),
        can_take_over: true,
        ..wire::Busy::default()
    };
    let cancel = ui::intent::Intent::CancelConnect as fn(u64) -> ui::intent::Intent;
    let disconnect = ui::intent::Intent::Disconnect as fn(u64) -> ui::intent::Intent;
    let table = [
        (Phase::Starting, cancel, Command::Cancel),
        (Phase::Authenticating, cancel, Command::Cancel),
        (
            Phase::AwaitingApproval {
                code: "123456".to_owned(),
            },
            cancel,
            Command::Cancel,
        ),
        (Phase::AwaitingTakeOver { busy }, cancel, Command::Cancel),
        (Phase::Streaming, disconnect, Command::Disconnect),
        (Phase::Reconnecting, disconnect, Command::Disconnect),
    ];
    for (given, expected, command) in table {
        let mut run = ready();
        let id = connect(&mut run, MINI);
        session(&mut run, id, Update::Phase(given.clone()));
        let close = view(&run, id).and_then(|view| view.close);
        assert_eq!(close, Some(intent(expected(id))), "{given:?}");
        let sent = run.feed(Event::Intent(close.unwrap_or_default()));
        assert_eq!(commands(&sent), [(id, command)], "{given:?}");
    }
}

#[test]
fn a_window_takes_input_only_while_streaming_under_control_and_grabs_the_keyboard_when_asked() {
    use ui::InputCapture::{FullKeyboard, Unspecified, Window};
    let table = [
        (Phase::Starting, Role::Control, false, Unspecified),
        (
            Phase::AwaitingApproval {
                code: "123456".to_owned(),
            },
            Role::Control,
            true,
            Unspecified,
        ),
        (Phase::Streaming, Role::Control, false, Window),
        (Phase::Streaming, Role::Control, true, FullKeyboard),
        (Phase::Streaming, Role::View, false, Unspecified),
        (Phase::Streaming, Role::View, true, Unspecified),
        (Phase::Reconnecting, Role::Control, false, Unspecified),
        (Phase::Reconnecting, Role::Control, true, Unspecified),
    ];
    for (given, role, full_keyboard, expected) in table {
        let mut run = ready();
        let id = connect(&mut run, MINI);
        session(&mut run, id, Update::Phase(Phase::Streaming));
        session(&mut run, id, Update::Started { role });
        send(
            &mut run,
            ui::intent::Intent::SetFullKeyboard(ui::SessionFlag {
                session: id,
                on: full_keyboard,
            }),
        );
        session(&mut run, id, Update::Phase(given.clone()));
        let capture = view(&run, id).map(|view| view.capture());
        assert_eq!(capture, Some(expected), "{given:?} {role:?} {full_keyboard}");
    }
}

#[test]
fn a_session_that_has_not_said_its_role_takes_no_input() {
    let mut run = ready();
    let id = streaming(&mut run);
    assert_eq!(
        view(&run, id).map(|view| view.capture()),
        Some(ui::InputCapture::Unspecified)
    );
}

#[test]
fn a_card_has_no_ending_while_its_session_runs() {
    let mut run = ready();
    let id = connect(&mut run, MINI);
    assert_eq!(card(&run, MINI).ending, None);
    session(&mut run, id, Update::Phase(Phase::Streaming));
    assert_eq!(card(&run, MINI).ending, None);
}

#[test]
fn dismissing_the_ending_takes_it_off_the_card() {
    let mut run = ready();
    let id = streaming(&mut run);
    session(&mut run, id, ended(wire::EndReason::HostEnded, ""));
    let dismiss = card(&run, MINI).ending.and_then(|ending| ending.dismiss);
    assert_eq!(dismiss, Some(intent(ui::intent::Intent::DismissSession(id))));
    run.feed(Event::Intent(dismiss.unwrap_or_default()));
    assert_eq!(card(&run, MINI).ending, None);
    assert_eq!(view(&run, id), None);
}

#[test]
fn pressing_the_endings_button_to_view_again_and_then_closing_it_keeps_the_new_session() {
    let mut run = ready();
    let id = streaming(&mut run);
    session(&mut run, id, ended(wire::EndReason::TakenOver, "iPad"));
    let ending = card(&run, MINI).ending.unwrap_or_default();
    let again = ending
        .cause
        .and_then(|cause| cause.remedy)
        .and_then(|remedy| remedy.action);
    let Some(ui::remedy::Action::Send(again)) = again else {
        panic!("the ending offers to view again");
    };
    let restarted = run.feed(Event::Intent(again));
    assert_eq!(started_session(&restarted), Some(id));
    let closed = run.feed(Event::Intent(ending.dismiss.unwrap_or_default()));
    assert_eq!(commands(&closed), []);
    session(&mut run, id, Update::Phase(Phase::Streaming));
    assert_eq!(phase(&run, id), Some(ui::session_phase::Phase::Streaming(())));
    assert_eq!(card(&run, MINI).ending, None);
}

#[test]
fn a_late_close_from_a_window_that_already_ended_leaves_its_words_on_the_card() {
    let mut run = ready();
    let id = streaming(&mut run);
    session(&mut run, id, ended(wire::EndReason::HostEnded, ""));
    let late = send(&mut run, ui::intent::Intent::Disconnect(id));
    assert_eq!(commands(&late), []);
    assert!(card(&run, MINI).ending.is_some());
}

#[test]
fn disconnecting_a_live_session_asks_it_to_end() {
    let mut run = ready();
    let id = streaming(&mut run);
    assert_eq!(
        commands(&send(&mut run, ui::intent::Intent::Disconnect(id))),
        [(id, Command::Disconnect)]
    );
}

#[test]
fn dismissing_a_session_that_has_not_ended_leaves_it_running() {
    let mut run = ready();
    let id = streaming(&mut run);
    let dismissed = send(&mut run, ui::intent::Intent::DismissSession(id));
    assert_eq!(commands(&dismissed), []);
    assert_eq!(phase(&run, id), Some(ui::session_phase::Phase::Streaming(())));
}

#[test]
fn a_session_that_dies_ends_with_a_diagnostic_id_and_the_next_connect_starts_afresh() {
    let mut run = ready();
    let id = streaming(&mut run);
    let stopped = run.feed(Event::SessionStopped {
        id,
        reason: "session-panic",
    });
    assert!(stopped.contains(&Action::CloseSession { id }));
    assert_eq!(view(&run, id), None);
    let cause = ending(&run);
    let Some(ui::end_cause::Cause::Problem(problem)) = cause.cause else {
        panic!("problem");
    };
    assert_eq!(
        problem.problem,
        Some(ui::problem::Problem::Unexpected("session-panic".to_owned()))
    );
    assert_eq!(
        remedy_of(Some(&problem)),
        Some(sends(ui::intent::Intent::CopyDiagnostics(())))
    );
    let again = send(&mut run, ui::intent::Intent::Connect(MINI.to_owned()));
    let [next] = opened(&again)[..] else {
        panic!("a new session");
    };
    assert_ne!(next, id);
    assert_eq!(view(&run, id), None);
}

#[test]
fn a_session_shows_its_stats_once_streaming() {
    let mut run = ready();
    let id = streaming(&mut run);
    let size = wire::Size {
        width: 2560,
        height: 1440,
    };
    session(
        &mut run,
        id,
        Update::Stream(wire::StreamStarted {
            codec: wire::Codec::Hevc.into(),
            pixel_size: Some(size),
            display_id: 2,
            ..wire::StreamStarted::default()
        }),
    );
    session(
        &mut run,
        id,
        Update::Stats(StatsSample {
            at_us: 2_000_000,
            rtt_us: 18_900,
            path: Some(Route::Direct),
            bitrate_bps: 12_000_000,
            fps: 60,
            loss_permille: 2,
            latency: Some(LatencySplit {
                host_us: 4_000,
                network_us: 9_000,
                decode_us: 3_000,
                present_us: 5_000,
            }),
        }),
    );
    let shown = view(&run, id).unwrap();
    assert_eq!(shown.active_display, 2);
    assert_eq!(
        shown.stats,
        Some(ui::SessionStats {
            rtt_ms: 18,
            path: ui::Path::Direct.into(),
            bitrate_bps: 12_000_000,
            fps: 60,
            loss_permille: 2,
            codec: wire::Codec::Hevc.into(),
            pixel_size: Some(size),
            latency: Some(ui::LatencySplit {
                host_us: 4_000,
                network_us: 9_000,
                decode_us: 3_000,
                present_us: 5_000,
            }),
        })
    );
}

#[test]
fn a_relayed_session_says_so_unless_the_host_has_something_more_important() {
    let mut relayed = mini();
    relayed.route = Some(Route::Derp);
    let (mut run, _) = home(vec![relayed], known(&[(MINI, "Mac mini")]));
    let id = streaming(&mut run);
    let notice = |run: &Run| problem_of(view(run, id).unwrap().notice.as_ref());
    assert_eq!(notice(&run), Some(ui::problem::Problem::Relayed(())));
    session(
        &mut run,
        id,
        Update::Notice(Some(Problem::PermissionMissing(PermissionKind::Input))),
    );
    assert_eq!(
        notice(&run),
        Some(ui::problem::Problem::PermissionMissing(
            wire::PermissionKind::Input.into()
        ))
    );
    session(&mut run, id, Update::Notice(Some(Problem::LockedUnviewable)));
    assert_eq!(notice(&run), Some(ui::problem::Problem::LockedUnviewable(())));
    session(&mut run, id, Update::Notice(None));
    assert_eq!(notice(&run), Some(ui::problem::Problem::Relayed(())));
}

#[test]
fn cursor_updates_go_straight_to_the_shell_without_a_new_state() {
    let mut run = ready();
    let id = streaming(&mut run);
    run.advance(Duration::from_secs(1));
    let moved = session(
        &mut run,
        id,
        Update::Cursor(CursorUpdate::Moved(SurfacePoint { x: 10.5, y: 20.0 })),
    );
    assert_eq!(
        moved,
        [Action::Cursor(Box::new(ui::CursorUpdate {
            session: id,
            update: Some(ui::cursor_update::Update::Moved(ui::SurfacePoint {
                x: 10.5,
                y: 20.0
            })),
        }))]
    );
    let shape = session(
        &mut run,
        id,
        Update::Cursor(CursorUpdate::Set {
            id: 3,
            visible: false,
        }),
    );
    assert!(matches!(
        &shape[..],
        [Action::Cursor(cursor)] if cursor.update == Some(ui::cursor_update::Update::Set(wire::CursorSet { id: 3, visible: false }))
    ));
    assert_eq!(emitted(&timed(run.advance(Duration::from_secs(1)))), []);
}

#[test]
fn finished_transfers_are_announced_once_with_their_number_of_files() {
    let mut run = ready();
    let id = streaming(&mut run);
    let paths = vec![
        "/Users/alice/a.txt".to_owned(),
        "/Users/alice/b.txt".to_owned(),
        "/Users/alice/c".to_owned(),
    ];
    send(
        &mut run,
        ui::intent::Intent::SendFiles(ui::SendFiles { session: id, paths }),
    );
    let progress = |done_bytes| TransferProgress {
        id: 5,
        incoming: false,
        name: "a.txt".to_owned(),
        done_bytes,
        total_bytes: 100,
        refusal: None,
    };
    assert_eq!(
        notices(&session(&mut run, id, Update::Transfer(progress(40)))),
        []
    );
    assert_eq!(view(&run, id).unwrap().transfers.len(), 1);
    let done = session(&mut run, id, Update::Transfer(progress(100)));
    assert_eq!(
        notices(&done),
        [announced(ui::notice::Notice::TransferDone(
            ui::notice::TransferDone {
                session: id,
                files: 3
            }
        ))]
    );
    assert_eq!(view(&run, id).unwrap().transfers, []);
    assert_eq!(
        notices(&session(&mut run, id, Update::Transfer(progress(100)))),
        []
    );
}

#[test]
fn received_files_count_only_files_not_folders() {
    let mut run = ready();
    let id = streaming(&mut run);
    let entry = |path: &str, directory| wire::FileEntry {
        path: path.to_owned(),
        size: 10,
        directory,
    };
    session(
        &mut run,
        id,
        Update::IncomingFiles(vec![
            entry("a.txt", false),
            entry("photos", true),
            entry("photos/b.png", false),
        ]),
    );
    assert_eq!(view(&run, id).unwrap().incoming_files.len(), 3);
    send(
        &mut run,
        ui::intent::Intent::ReceiveFiles(ui::ReceiveFiles {
            session: id,
            folder: "/Users/alice/Downloads".to_owned(),
        }),
    );
    let done = session(
        &mut run,
        id,
        Update::Transfer(TransferProgress {
            id: 9,
            incoming: true,
            name: "a.txt".to_owned(),
            done_bytes: 20,
            total_bytes: 20,
            refusal: None,
        }),
    );
    assert_eq!(
        notices(&done),
        [announced(ui::notice::Notice::TransferDone(
            ui::notice::TransferDone {
                session: id,
                files: 2
            }
        ))]
    );
}

#[test]
fn a_refused_transfer_stays_listed_with_its_reason() {
    let mut run = ready();
    let id = streaming(&mut run);
    let refused = session(
        &mut run,
        id,
        Update::Transfer(TransferProgress {
            id: 2,
            incoming: true,
            name: "big.iso".to_owned(),
            done_bytes: 0,
            total_bytes: 0,
            refusal: Some(wire::FileRefusal::NoSpace),
        }),
    );
    assert_eq!(notices(&refused), []);
    assert_eq!(
        view(&run, id).unwrap().transfers[0].refusal,
        i32::from(wire::FileRefusal::NoSpace)
    );
}

#[test]
fn thumbnails_from_a_session_are_saved_only_when_allowed() {
    let mut run = ready();
    let id = streaming(&mut run);
    let png = Bytes::from_static(b"png");
    assert!(
        session(&mut run, id, Update::Thumbnail(png.clone())).contains(&Action::SaveThumbnail {
            node: MINI.to_owned(),
            png: png.clone(),
        })
    );
    send(
        &mut run,
        ui::intent::Intent::SetSettings(ui::Settings {
            save_last_screen: false,
            data_saver: false,
            check_for_updates: true,
        }),
    );
    assert!(
        !session(&mut run, id, Update::Thumbnail(png))
            .iter()
            .any(|action| matches!(action, Action::SaveThumbnail { .. }))
    );
}

#[test]
fn escape_from_the_host_turns_the_full_keyboard_off() {
    let mut run = ready();
    let id = streaming(&mut run);
    send(
        &mut run,
        ui::intent::Intent::SetFullKeyboard(ui::SessionFlag {
            session: id,
            on: true,
        }),
    );
    assert!(view(&run, id).unwrap().full_keyboard);
    session(&mut run, id, Update::Escape);
    assert!(!view(&run, id).unwrap().full_keyboard);
}

#[test]
fn the_session_reports_its_role_displays_and_keyboard() {
    let mut stored = known(&[(MINI, "Desk PC")]);
    if let Some(record) = stored.hosts.hosts.get_mut(MINI) {
        record.os = wire::Os::Windows.into();
    }
    let (mut run, _) = home(vec![mini()], stored);
    let id = streaming(&mut run);
    session(&mut run, id, Update::Started { role: Role::View });
    let display = wire::Display {
        id: 1,
        name: "Built-in".to_owned(),
        ..wire::Display::default()
    };
    session(&mut run, id, Update::Displays(vec![display.clone()]));
    let shown = view(&run, id).unwrap();
    assert_eq!(shown.role, i32::from(wire::Role::View));
    assert_eq!(shown.displays, [display]);
    assert_eq!(
        shown.keyboard,
        Some(ui::KeyboardPrefs {
            swap_command_control: true,
            caps_lock_switches_input: false,
        })
    );
}

#[test]
fn only_a_windows_host_under_control_offers_ctrl_alt_del() {
    let cases = [
        (wire::Os::Windows, Role::Control, true),
        (wire::Os::Windows, Role::View, false),
        (wire::Os::Macos, Role::Control, false),
        (wire::Os::Linux, Role::Control, false),
    ];
    for (os, role, offered) in cases {
        let mut stored = known(&[(MINI, "Desk PC")]);
        if let Some(record) = stored.hosts.hosts.get_mut(MINI) {
            record.os = os.into();
        }
        let (mut run, _) = home(vec![mini()], stored);
        let id = streaming(&mut run);
        session(&mut run, id, Update::Started { role });
        assert_eq!(view(&run, id).unwrap().ctrl_alt_del, offered, "{os:?} {role:?}");
    }
}

#[test]
fn what_a_session_learns_about_the_host_is_remembered() {
    let mut run = ready();
    let id = streaming(&mut run);
    let mut record = HostRecord::new(MINI);
    record.name = "Mac mini".to_owned();
    record.last_display = 2;
    let saved = session(&mut run, id, Update::Remember(record));
    assert!(saved.iter().any(|action| matches!(
        action,
        Action::SaveHosts(hosts) if hosts.hosts[MINI].last_display == 2
    )));
    session(&mut run, id, Update::Welcome(Box::new(welcome("Mac mini Pro"))));
    assert_eq!(card(&run, MINI).name, "Mac mini Pro");
    assert!(matches!(
        card_status(&run, MINI),
        ui::machine_status::Status::Online(_)
    ));
}

#[test]
fn a_session_ending_with_a_changed_key_marks_the_card_until_the_key_is_forgotten() {
    let pinned = Fingerprint([7; 32]);
    let mut stored = known(&[(MINI, "Mac mini")]);
    if let Some(record) = stored.hosts.hosts.get_mut(MINI) {
        record.pin = Some(pinned);
    }
    let (mut run, _) = home(vec![mini()], stored);
    let id = connect(&mut run, MINI);
    session(
        &mut run,
        id,
        Update::Phase(Phase::Ended(EndCause::Problem(Problem::HostKeyChanged))),
    );
    assert_eq!(
        problem_of(card(&run, MINI).problem.as_ref()),
        Some(ui::problem::Problem::HostKeyChanged(()))
    );
    send(&mut run, ui::intent::Intent::DismissSession(id));
    let forgot = send(&mut run, ui::intent::Intent::ForgetHostKey(MINI.to_owned()));
    assert!(forgot.iter().any(|action| matches!(
        action,
        Action::SaveHosts(hosts) if hosts.hosts[MINI].pin.is_none()
    )));
    assert!(forgot.contains(&Action::CloseSession { id }));
    assert_eq!(card(&run, MINI).problem, None);
    assert!(card(&run, MINI).primary_action.is_some());
}

#[test]
fn a_session_that_finds_the_host_offline_shows_the_card_offline() {
    let mut run = ready();
    let id = connect(&mut run, MINI);
    session(
        &mut run,
        id,
        Update::Phase(Phase::Ended(EndCause::Problem(Problem::HostOffline))),
    );
    assert!(matches!(
        card_status(&run, MINI),
        ui::machine_status::Status::Offline(_)
    ));
}
