use std::collections::BTreeSet;

use openremote_proto::{ipc, ui, wire};

use super::*;
use crate::words::reached;

type Kind = ui::problem::Problem;
type Mark = ui::card_face::Mark;
type Face = ui::card_presence::Face;
type Phase = ui::session_phase::Phase;

const NOW: i64 = 1_797_612_000;
const STRINGS: [(Language, &str); 2] = [
    (Language::En, include_str!("../../../../design/strings/en.toml")),
    (Language::Ko, include_str!("../../../../design/strings/ko.toml")),
];
const PASS_KEYS: [&str; 32] = [
    "help.",
    "problem.",
    "end.",
    "phase.",
    "file_refusal.",
    "deny_hint.",
    "setup_step.",
    "os.",
    "path.",
    "machine.status.",
    "readiness.",
    "card.busy.",
    "card.offline",
    "card.locked",
    "time.",
    "size.",
    "codec.",
    "session.connection.",
    "session.tools.display",
    "session.tools.files",
    "session.files.sending",
    "session.files.receiving",
    "session.files.transferring_many",
    "session.remote_screen",
    "home.card",
    "home.tooltip",
    "pairing.checking",
    "notice.",
    "approval.request",
    "approval.approve",
    "approval.deny",
    "host.idle",
];
const SHELL_KEYS: [&str; 8] = [
    "phase.awaiting_approval.title",
    "phase.awaiting_approval.action",
    "phase.awaiting_take_over.action",
    "phase.awaiting_take_over.cancel",
    "phase.reconnecting.action",
    "problem.host_key_changed.pinned",
    "problem.host_key_changed.forget",
    "session.connection.overlay",
];

fn machine() -> ui::Machine {
    named("Mac mini")
}

fn named(name: &str) -> ui::Machine {
    ui::Machine {
        id: format!("node-{}", name.len()),
        name: name.to_owned(),
        os: wire::Os::Macos.into(),
        status: Some(online(ui::Path::Direct, 12)),
        ..ui::Machine::default()
    }
}

fn online(path: ui::Path, rtt_ms: u32) -> ui::MachineStatus {
    ui::MachineStatus {
        status: Some(ui::machine_status::Status::Online(ui::machine_status::Online {
            path: path.into(),
            rtt_ms,
        })),
    }
}

fn offline(last_seen_unix_s: i64) -> ui::MachineStatus {
    ui::MachineStatus {
        status: Some(ui::machine_status::Status::Offline(ui::machine_status::Offline {
            last_seen_unix_s,
        })),
    }
}

fn problem(kind: Kind, label: &str) -> ui::Problem {
    ui::Problem {
        problem: Some(kind),
        remedy: Some(remedy(label)),
        ..ui::Problem::default()
    }
}

fn remedy(label: &str) -> ui::Remedy {
    ui::Remedy {
        label: label.to_owned(),
        action: Some(ui::remedy::Action::Close(())),
        ..ui::Remedy::default()
    }
}

fn with_problem(kind: Kind) -> ui::Machine {
    let label = format!("{}.action", crate::problem_key(&kind));
    ui::Machine {
        problem: Some(problem(kind, &label)),
        ..machine()
    }
}

fn busy(user: &str, role: wire::Role, mine: bool) -> wire::Busy {
    wire::Busy {
        device_name: "iPad".to_owned(),
        user_name: user.to_owned(),
        can_take_over: mine,
        role: role.into(),
        device_os: wire::Os::Ipados.into(),
        ..wire::Busy::default()
    }
}

fn hint(hint: ui::deny_hint::Hint) -> ui::DenyHint {
    ui::DenyHint { hint: Some(hint) }
}

fn presented(state: ui::AppState, language: Language) -> ui::AppState {
    let mut state = state;
    present(&mut state, language, NOW);
    state
}

fn cards(machines: Vec<ui::Machine>, language: Language) -> Vec<ui::CardFace> {
    let state = ui::AppState {
        machines,
        ..ui::AppState::default()
    };
    presented(state, language)
        .machines
        .into_iter()
        .map(|machine| machine.card.unwrap_or_default())
        .collect()
}

fn card(machine: ui::Machine) -> ui::CardFace {
    cards(vec![machine], Language::En).remove(0)
}

fn session_state(session: ui::SessionView, language: Language) -> ui::SessionView {
    let state = ui::AppState {
        machines: vec![machine()],
        sessions: vec![ui::SessionView {
            machine: machine().id,
            ..session
        }],
        ..ui::AppState::default()
    };
    presented(state, language).sessions.remove(0)
}

fn phase(phase: Phase) -> ui::SessionPhase {
    ui::SessionPhase { phase: Some(phase) }
}

fn card_ending(cause: ui::end_cause::Cause, by_device: &str, label: &str) -> ui::CardEnding {
    ui::CardEnding {
        cause: Some(ui::EndCause {
            cause: Some(cause),
            by_device: by_device.to_owned(),
            remedy: Some(remedy(label)),
            ..ui::EndCause::default()
        }),
        dismiss: Some(ui::Intent {
            intent: Some(ui::intent::Intent::DismissSession(7)),
        }),
    }
}

fn session(role: wire::Role, displays: u32, active: u32) -> ui::SessionView {
    ui::SessionView {
        id: 1,
        role: role.into(),
        displays: (1..=displays)
            .map(|id| wire::Display {
                id,
                ..wire::Display::default()
            })
            .collect(),
        active_display: active,
        incoming_files: vec![wire::FileEntry::default(); 2],
        ..ui::SessionView::default()
    }
}

fn host(enabled: bool, readiness: ipc::Readiness) -> ipc::HostStatus {
    ipc::HostStatus {
        enabled,
        readiness: readiness.into(),
        ..ipc::HostStatus::default()
    }
}

fn hosting(host: ipc::HostStatus, language: Language) -> ui::HostingView {
    let state = ui::AppState {
        host: Some(host),
        ..ui::AppState::default()
    };
    presented(state, language).hosting.unwrap_or_default()
}

fn request() -> ipc::ApprovalRequest {
    ipc::ApprovalRequest {
        key_sha256: vec![7; 32].into(),
        device_name: "iPad".to_owned(),
        user_name: "alice".to_owned(),
        code: "482913".to_owned(),
        device_os: wire::Os::Ipados.into(),
    }
}

fn visiting(user: &str, device: &str, mine: bool) -> wire::Busy {
    wire::Busy {
        user_name: user.to_owned(),
        device_name: device.to_owned(),
        ..busy(user, wire::Role::View, mine)
    }
}

fn noticed(kind: ui::notice::Notice, language: Language) -> String {
    presented_notice(
        ui::Notice {
            notice: Some(kind),
            ..ui::Notice::default()
        },
        language,
    )
    .title
}

fn presented_notice(notice: ui::Notice, language: Language) -> ui::Notice {
    let mut notice = notice;
    present_notice(&mut notice, language);
    notice
}

fn decisions() -> Vec<ui::NoticeAction> {
    [("approval.approve", true), ("approval.deny", false)]
        .map(|(label, approve)| ui::NoticeAction {
            label: label.to_owned(),
            send: Some(ui::Intent {
                intent: Some(ui::intent::Intent::DecideApproval(ui::DecideApproval {
                    key_sha256: request().key_sha256,
                    approve,
                })),
            }),
            ..ui::NoticeAction::default()
        })
        .into()
}

fn transfer(incoming: bool, done_bytes: u64, total_bytes: u64, refusal: wire::FileRefusal) -> ui::Transfer {
    ui::Transfer {
        incoming,
        name: "report.pdf".to_owned(),
        done_bytes,
        total_bytes,
        refusal: refusal.into(),
        ..ui::Transfer::default()
    }
}

fn moving(incoming: bool) -> ui::Transfer {
    transfer(incoming, 3, 10, wire::FileRefusal::Unspecified)
}

#[test]
fn an_offline_machine_or_one_needing_unattended_mode_is_dimmed() {
    let dimmed = [
        ui::Machine {
            status: Some(offline(0)),
            ..machine()
        },
        with_problem(Kind::UnattendedRequired(())),
        with_problem(Kind::HostOffline(ui::problem::HostOffline::default())),
    ];
    for machine in dimmed {
        assert_eq!(card(machine).mark, Some(Mark::Dimmed(())));
    }
}

#[test]
fn an_offline_machine_says_how_long_ago_it_turned_off_or_just_that_it_is_off() {
    let seen = ui::Machine {
        status: Some(offline(NOW - 12_000)),
        ..machine()
    };
    let faces = cards(vec![seen.clone()], Language::Ko);
    assert_eq!(card(seen).status, "Turned off 3 hours ago");
    assert_eq!(faces[0].status, "3시간 전 꺼짐");
    let unknown = ui::Machine {
        status: Some(offline(0)),
        ..machine()
    };
    assert_eq!(card(unknown).status, "Off");
    let reported = ui::Machine {
        problem: Some(problem(
            Kind::HostOffline(ui::problem::HostOffline {
                last_seen_unix_s: NOW - 90,
            }),
            "problem.host_offline.action",
        )),
        ..machine()
    };
    assert_eq!(card(reported).status, "Turned off a minute ago");
}

#[test]
fn the_pass_says_when_the_earliest_time_on_screen_next_changes() {
    let mut state = ui::AppState {
        machines: vec![
            ui::Machine {
                status: Some(offline(NOW - 12_000)),
                ..machine()
            },
            ui::Machine {
                status: Some(offline(NOW - 30)),
                ..named("Studio PC")
            },
        ],
        ..ui::AppState::default()
    };
    assert_eq!(present(&mut state, Language::En, NOW), Some(NOW + 30));
    let mut quiet = ui::AppState {
        machines: vec![machine()],
        ..ui::AppState::default()
    };
    assert_eq!(present(&mut quiet, Language::En, NOW), None);
}

#[test]
fn a_locked_machine_shows_a_lock_and_says_so() {
    let locked = card(with_problem(Kind::LockedUnviewable(())));
    assert_eq!(locked.mark, Some(Mark::Locked(())));
    assert_eq!(locked.status, "Locked");
}

#[test]
fn someone_elses_session_shows_their_initial_and_a_ring_only_while_they_control() {
    let control = card(ui::Machine {
        busy: Some(busy("alice", wire::Role::Control, false)),
        ..machine()
    });
    assert_eq!(
        control.mark,
        Some(Mark::Presence(ui::CardPresence {
            face: Some(Face::Initial("A".to_owned())),
            ring: true,
        }))
    );
    assert_eq!(control.status, "Controlled from alice’s iPad");
    let view = card(ui::Machine {
        busy: Some(busy("", wire::Role::View, false)),
        ..machine()
    });
    assert_eq!(
        view.mark,
        Some(Mark::Presence(ui::CardPresence {
            face: Some(Face::Initial("I".to_owned())),
            ring: false,
        }))
    );
    let korean = card(ui::Machine {
        busy: Some(busy("민수", wire::Role::View, false)),
        ..machine()
    });
    assert_eq!(
        korean.mark,
        Some(Mark::Presence(ui::CardPresence {
            face: Some(Face::Initial("민".to_owned())),
            ring: false,
        }))
    );
}

#[test]
fn your_own_session_shows_the_icon_of_your_device_instead_of_an_initial() {
    let mine = card(ui::Machine {
        busy: Some(busy("alice", wire::Role::View, true)),
        ..machine()
    });
    assert_eq!(
        mine.mark,
        Some(Mark::Presence(ui::CardPresence {
            face: Some(Face::Device(wire::Os::Ipados.into())),
            ring: false,
        }))
    );
    assert_eq!(mine.status, "Viewed from your iPad");
}

#[test]
fn any_other_problem_asks_for_attention_and_names_itself_as_the_status() {
    let disabled = card(with_problem(Kind::HostDisabled(())));
    assert_eq!(disabled.mark, Some(Mark::Attention(())));
    assert_eq!(
        Some(disabled.status.as_str()),
        render_title("problem.host_disabled.title", "Mac mini").as_deref()
    );
}

fn render_title(key: &str, name: &str) -> Option<String> {
    crate::generated::strings::render(Language::En, key, &[("name", name)])
}

#[test]
fn an_online_machine_shows_its_path_and_round_trip() {
    assert_eq!(card(machine()).mark, None);
    let table = [
        (online(ui::Path::Direct, 12), "Direct · 12 ms"),
        (online(ui::Path::PeerRelay, 9), "Nearby relay · 9 ms"),
        (online(ui::Path::Derp, 80), "Relayed · 80 ms"),
        (online(ui::Path::Unspecified, 0), "Checking"),
        (
            ui::MachineStatus {
                status: Some(ui::machine_status::Status::Checking(())),
            },
            "Checking",
        ),
    ];
    for (status, expected) in table {
        let shown = card(ui::Machine {
            status: Some(status),
            ..machine()
        });
        assert_eq!(shown.status, expected);
    }
}

#[test]
fn the_card_label_names_the_machine_its_system_and_its_status() {
    let shown = card(machine());
    assert_eq!(shown.label, "Mac mini, macOS, Direct · 12 ms");
    assert_eq!(shown.tooltip, "Mac mini · Direct · 12 ms");
}

#[test]
fn problem_titles_name_the_owner_the_busy_person_or_the_machine() {
    let owner = card(with_problem(Kind::NotAllowed(hint(
        ui::deny_hint::Hint::OtherOwner("bob@example.com".to_owned()),
    ))));
    assert_eq!(
        owner.status,
        "This is bob@example.com’s computer. bob@example.com needs to let you in"
    );
    let state = presented(
        ui::AppState {
            machines: vec![with_problem(Kind::HostBusy(busy(
                "alice",
                wire::Role::Control,
                false,
            )))],
            ..ui::AppState::default()
        },
        Language::En,
    );
    let busy_problem = state.machines[0].problem.clone().unwrap_or_default();
    assert_eq!(busy_problem.title, "Being viewed from alice’s iPad");
    assert_eq!(busy_problem.remedy.unwrap_or_default().text, "Close");
}

#[test]
fn the_screen_problem_has_no_name_and_its_button_says_what_it_does() {
    let state = presented(
        ui::AppState {
            problem: Some(problem(
                Kind::TailscaleStopped(()),
                "problem.tailscale_stopped.action",
            )),
            ..ui::AppState::default()
        },
        Language::En,
    );
    let shown = state.problem.unwrap_or_default();
    assert_ne!(shown.title, "");
    assert!(!shown.title.contains('{'), "{}", shown.title);
    assert_ne!(shown.remedy.unwrap_or_default().text, "");
}

#[test]
fn a_card_ending_says_why_the_session_ended_and_keeps_the_way_to_dismiss_it() {
    let taken = ui::Machine {
        ending: Some(card_ending(
            ui::end_cause::Cause::Reason(wire::EndReason::TakenOver.into()),
            "iPad",
            "end.taken_over.action",
        )),
        ..machine()
    };
    let state = presented(
        ui::AppState {
            machines: vec![taken.clone()],
            ..ui::AppState::default()
        },
        Language::En,
    );
    let shown = state.machines[0].ending.clone().unwrap_or_default();
    let cause = shown.cause.unwrap_or_default();
    assert_eq!(cause.title, "Now viewing on iPad");
    assert_eq!(cause.remedy.unwrap_or_default().text, "View Here Again");
    assert_eq!(shown.dismiss, taken.ending.and_then(|ending| ending.dismiss));
}

#[test]
fn a_card_ending_with_a_problem_names_the_machine_with_the_right_particle() {
    let lost = |name: &str| ui::Machine {
        ending: Some(card_ending(
            ui::end_cause::Cause::Problem(problem(
                Kind::ConnectionLost(()),
                "problem.connection_lost.action",
            )),
            "",
            "problem.connection_lost.action",
        )),
        ..named(name)
    };
    let state = presented(
        ui::AppState {
            machines: vec![lost("작업실"), lost("Mac mini")],
            ..ui::AppState::default()
        },
        Language::Ko,
    );
    let titles: Vec<String> = state
        .machines
        .into_iter()
        .filter_map(|machine| machine.ending?.cause)
        .map(|cause| cause.title)
        .collect();
    assert_eq!(
        titles,
        ["작업실과의 연결이 끊겼어요", "Mac mini와의 연결이 끊겼어요"]
    );
}

#[test]
fn a_hidden_machine_explains_itself_with_a_title_and_a_short_reason() {
    let hidden = |hint: Option<ui::DenyHint>| ui::HiddenMachine {
        id: "node-pc".to_owned(),
        name: "Studio PC".to_owned(),
        os: wire::Os::Windows.into(),
        hint,
        remedy: Some(remedy("problem.not_allowed.host_tagged.action")),
        ..ui::HiddenMachine::default()
    };
    let state = presented(
        ui::AppState {
            hidden_machines: vec![
                hidden(Some(hint(ui::deny_hint::Hint::HostTagged(
                    ui::deny_hint::HostTagged::default(),
                )))),
                hidden(Some(hint(ui::deny_hint::Hint::OtherOwner("bob".to_owned())))),
                hidden(None),
            ],
            ..ui::AppState::default()
        },
        Language::En,
    );
    let reasons: Vec<&str> = state
        .hidden_machines
        .iter()
        .map(|hidden| hidden.reason.as_str())
        .collect();
    assert_eq!(reasons, ["Needs policy", "Needs bob’s OK", "No access"]);
    assert!(
        state
            .hidden_machines
            .iter()
            .all(|hidden| !hidden.title.is_empty())
    );
    assert!(
        state.hidden_machines[0]
            .remedy
            .as_ref()
            .is_some_and(|remedy| !remedy.text.is_empty())
    );
}

#[test]
fn each_phase_has_its_sentence_and_backdrop() {
    let approval = Phase::AwaitingApproval(ui::session_phase::AwaitingApproval {
        code: "482913".to_owned(),
    });
    let table = [
        (None, "Connecting to Mac mini", ui::StageBackdrop::Clear),
        (
            Some(Phase::Starting(())),
            "Connecting to Mac mini",
            ui::StageBackdrop::Clear,
        ),
        (
            Some(Phase::Authenticating(())),
            "Confirming with biometrics",
            ui::StageBackdrop::Clear,
        ),
        (
            Some(approval),
            "Approve this device on Mac mini",
            ui::StageBackdrop::Blurred,
        ),
        (
            Some(Phase::AwaitingTakeOver(busy("alice", wire::Role::View, false))),
            "iPad is viewing it. Continue here?",
            ui::StageBackdrop::Blurred,
        ),
        (
            Some(Phase::Streaming(())),
            "Connected to Mac mini",
            ui::StageBackdrop::Clear,
        ),
        (
            Some(Phase::Reconnecting(())),
            "Reconnecting",
            ui::StageBackdrop::Faded,
        ),
    ];
    for (shown_phase, text, backdrop) in table {
        let shown = session_state(
            ui::SessionView {
                phase: shown_phase.map(phase),
                ..ui::SessionView::default()
            },
            Language::En,
        );
        let stage = shown.stage.unwrap_or_default();
        assert_eq!((stage.text.as_str(), stage.backdrop()), (text, backdrop));
    }
}

#[test]
fn the_approval_code_is_grouped_for_the_eyes_and_spaced_for_the_ears() {
    let shown = session_state(
        ui::SessionView {
            phase: Some(phase(Phase::AwaitingApproval(
                ui::session_phase::AwaitingApproval {
                    code: "482913".to_owned(),
                },
            ))),
            ..ui::SessionView::default()
        },
        Language::En,
    );
    assert_eq!(
        shown.stage.and_then(|stage| stage.code),
        Some(ui::ApprovalCode {
            grouped: "482 913".to_owned(),
            spoken: "Approval code 4 8 2 9 1 3".to_owned(),
        })
    );
    assert_eq!(session::grouped("1234"), "123 4");
    assert_eq!(session::grouped(""), "");
}

#[test]
fn the_display_number_appears_only_when_there_are_several_displays() {
    let tools = |displays, active| {
        session_state(session(wire::Role::Control, displays, active), Language::En)
            .tools
            .unwrap_or_default()
    };
    let none = tools(0, 0);
    assert_eq!((none.display.as_str(), none.display_number), ("", 0));
    let one = tools(1, 1);
    assert_eq!((one.display.as_str(), one.display_number), ("Display", 0));
    let second = tools(3, 2);
    assert_eq!((second.display.as_str(), second.display_number), ("Display 2", 2));
}

#[test]
fn view_only_sessions_have_no_files_or_keyboard_buttons() {
    let control = session_state(session(wire::Role::Control, 1, 1), Language::En)
        .tools
        .unwrap_or_default();
    assert_eq!(control.files, "Files, 2 to receive");
    assert_eq!(control.files_badge, 2);
    assert!(control.keyboard && !control.view_only);
    let view = session_state(session(wire::Role::View, 1, 1), Language::En)
        .tools
        .unwrap_or_default();
    assert_eq!((view.files.as_str(), view.files_badge), ("", 0));
    assert!(!view.keyboard && view.view_only);
    let quiet = session_state(
        ui::SessionView {
            incoming_files: Vec::new(),
            ..session(wire::Role::Control, 1, 1)
        },
        Language::En,
    );
    assert_eq!(quiet.tools.unwrap_or_default().files, "Files");
}

#[test]
fn the_connection_rows_show_only_what_is_known() {
    let bare = session_state(ui::SessionView::default(), Language::En);
    assert_eq!(bare.connection, Vec::<ui::StatRow>::new());
    let shown = session_state(
        ui::SessionView {
            path: ui::Path::Direct.into(),
            stats: Some(ui::SessionStats {
                rtt_ms: 14,
                bitrate_bps: 12_345_678,
                fps: 60,
                codec: wire::Codec::Hevc.into(),
                pixel_size: Some(wire::Size {
                    width: 2560,
                    height: 1440,
                }),
                latency: Some(ui::LatencySplit {
                    host_us: 4_000,
                    network_us: 7_250,
                    decode_us: 2_000,
                    present_us: 8_000,
                }),
                ..ui::SessionStats::default()
            }),
            ..ui::SessionView::default()
        },
        Language::En,
    );
    let rows: Vec<(&str, &str, &str)> = shown
        .connection
        .iter()
        .map(|row| (row.label.as_str(), row.value.as_str(), row.detail.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Path", "Direct", ""),
            ("Round trip", "14 ms", ""),
            ("Screen", "2560×1440 · 60 fps", ""),
            ("Codec", "HEVC", ""),
            ("Bitrate", "12.3 Mbps", ""),
            (
                "Input to screen",
                "21.3 ms",
                "Host 4 ms · Network 7.3 ms · Decode 2 ms · Display 8 ms"
            ),
        ]
    );
}

#[test]
fn incoming_files_show_their_name_and_size_and_folders_no_size() {
    let shown = session_state(
        ui::SessionView {
            incoming_files: vec![
                wire::FileEntry {
                    path: "photos/beach.jpg".to_owned(),
                    size: 2_400_000,
                    directory: false,
                },
                wire::FileEntry {
                    path: "photos".to_owned(),
                    size: 0,
                    directory: true,
                },
            ],
            ..ui::SessionView::default()
        },
        Language::Ko,
    );
    assert_eq!(
        shown.incoming,
        [
            ui::FileRow {
                name: "beach.jpg".to_owned(),
                size: "2.4MB".to_owned(),
            },
            ui::FileRow {
                name: "photos".to_owned(),
                size: String::new(),
            },
        ]
    );
}

#[test]
fn only_refused_transfers_have_a_sentence_of_their_own() {
    let shown = session_state(
        ui::SessionView {
            transfers: vec![
                moving(false),
                transfer(false, 10, 10, wire::FileRefusal::Unspecified),
                transfer(false, 0, 10, wire::FileRefusal::NoSpace),
                transfer(false, 0, 10, wire::FileRefusal::NotAllowed),
            ],
            ..ui::SessionView::default()
        },
        Language::En,
    );
    let rows: Vec<(&str, wire::FileRefusal)> = shown
        .transfers
        .iter()
        .map(|transfer| (transfer.title.as_str(), transfer.refusal()))
        .collect();
    assert_eq!(
        rows,
        [
            ("", wire::FileRefusal::Unspecified),
            ("", wire::FileRefusal::Unspecified),
            ("Mac mini is out of space", wire::FileRefusal::NoSpace),
            (
                "View-only sessions can’t send files",
                wire::FileRefusal::NotAllowed
            ),
        ]
    );
}

#[test]
fn every_moving_transfer_shares_one_bar_that_says_what_moves() {
    let several = |incoming: [bool; 2]| incoming.map(moving).to_vec();
    let table = [
        (vec![moving(false)], "Sending report.pdf", "report.pdf 보내는 중"),
        (vec![moving(true)], "Receiving report.pdf", "report.pdf 받는 중"),
        (several([false, false]), "Sending 2 files", "파일 2개 보내는 중"),
        (several([true, true]), "Receiving 2 files", "파일 2개 받는 중"),
        (
            several([true, false]),
            "Transferring 2 files",
            "파일 2개 주고받는 중",
        ),
    ];
    for (transfers, english, korean) in table {
        let bars = [Language::En, Language::Ko].map(|language| {
            session_state(
                ui::SessionView {
                    transfers: transfers.clone(),
                    ..ui::SessionView::default()
                },
                language,
            )
            .files_progress
            .unwrap_or_default()
        });
        assert_eq!(
            [bars[0].title.as_str(), bars[1].title.as_str()],
            [english, korean]
        );
        let count = u64::try_from(transfers.len()).unwrap_or_default();
        assert_eq!((bars[0].done_bytes, bars[0].total_bytes), (3 * count, 10 * count));
    }
}

#[test]
fn finished_and_refused_transfers_stay_out_of_the_bar() {
    let bar = |transfers: Vec<ui::Transfer>| {
        session_state(
            ui::SessionView {
                transfers,
                ..ui::SessionView::default()
            },
            Language::En,
        )
        .files_progress
    };
    let finished = transfer(true, 10, 10, wire::FileRefusal::Unspecified);
    let refused = transfer(false, 0, 10, wire::FileRefusal::NoSpace);
    let empty = transfer(false, 0, 0, wire::FileRefusal::Unspecified);
    assert_eq!(bar(vec![finished.clone(), refused.clone(), empty]), None);
    assert_eq!(bar(Vec::new()), None);
    assert_eq!(
        bar(vec![finished, refused, moving(false)]),
        Some(ui::FilesProgress {
            title: "Sending report.pdf".to_owned(),
            done_bytes: 3,
            total_bytes: 10,
        })
    );
}

#[test]
fn the_session_window_is_titled_after_its_machine_and_backed_by_its_last_screen() {
    let state = presented(
        ui::AppState {
            machines: vec![
                named("Studio PC"),
                ui::Machine {
                    thumbnail_path: "/cache/mini.png".to_owned(),
                    thumbnail_version: 4,
                    ..machine()
                },
            ],
            sessions: vec![
                ui::SessionView {
                    machine: machine().id,
                    ..ui::SessionView::default()
                },
                ui::SessionView {
                    machine: "node-gone".to_owned(),
                    ..ui::SessionView::default()
                },
            ],
            ..ui::AppState::default()
        },
        Language::En,
    );
    let shown: Vec<(&str, &str, u64)> = state
        .sessions
        .iter()
        .map(|session| {
            (
                session.title.as_str(),
                session.thumbnail_path.as_str(),
                session.thumbnail_version,
            )
        })
        .collect();
    assert_eq!(shown, [("Mac mini", "/cache/mini.png", 4), ("", "", 0)]);
}

#[test]
fn a_session_notice_names_the_machine() {
    let shown = session_state(
        ui::SessionView {
            notice: Some(problem(Kind::Relayed(()), "problem.relayed.action")),
            ..ui::SessionView::default()
        },
        Language::En,
    );
    let notice = shown.notice.unwrap_or_default();
    assert_ne!(notice.title, "");
    assert_ne!(notice.remedy.unwrap_or_default().text, "");
    assert_eq!(shown.screen_label, "Remote screen, Mac mini");
}

#[test]
fn readiness_is_only_shown_while_hosting() {
    assert_eq!(
        hosting(host(false, ipc::Readiness::Ready), Language::En).readiness,
        ""
    );
    assert_eq!(
        hosting(host(true, ipc::Readiness::Ready), Language::En).readiness,
        "Ready"
    );
    assert_eq!(
        hosting(host(true, ipc::Readiness::Unspecified), Language::En).readiness,
        ""
    );
    let state = presented(ui::AppState::default(), Language::En);
    assert_eq!(state.hosting, None);
}

#[test]
fn host_activity_says_who_is_connected_or_that_nobody_is() {
    assert_eq!(
        hosting(ipc::HostStatus::default(), Language::En).activity,
        "No devices connected"
    );
    let busy_host = ipc::HostStatus {
        current: Some(ipc::CurrentSession {
            device_name: "iPad".to_owned(),
            user_name: "alice".to_owned(),
            role: wire::Role::Control.into(),
            ..ipc::CurrentSession::default()
        }),
        ..ipc::HostStatus::default()
    };
    assert_eq!(
        hosting(busy_host, Language::En).activity,
        "Controlled from alice’s iPad"
    );
}

#[test]
fn the_host_indicator_lights_up_while_any_device_views_or_controls() {
    assert_eq!(
        hosting(ipc::HostStatus::default(), Language::En).indicator(),
        ui::HostIndicator::Idle
    );
    for role in [wire::Role::View, wire::Role::Control] {
        let visited = ipc::HostStatus {
            current: Some(ipc::CurrentSession {
                role: role.into(),
                ..ipc::CurrentSession::default()
            }),
            ..ipc::HostStatus::default()
        };
        assert_eq!(
            hosting(visited, Language::En).indicator(),
            ui::HostIndicator::Connected,
            "{role:?}"
        );
    }
}

#[test]
fn the_home_shows_the_screen_problem_first_then_the_cards_then_pairing_then_the_empty_home() {
    let screen_problem = || {
        Some(problem(
            Kind::TailscaleStopped(()),
            "problem.tailscale_stopped.action",
        ))
    };
    let cards = || vec![machine()];
    let pairing = || Some(ui::Pairing::default());
    let cases = [
        (ui::AppState::default(), ui::HomeLayout::Empty),
        (
            ui::AppState {
                hidden_machines: vec![ui::HiddenMachine::default()],
                ..ui::AppState::default()
            },
            ui::HomeLayout::Empty,
        ),
        (
            ui::AppState {
                pairing: pairing(),
                ..ui::AppState::default()
            },
            ui::HomeLayout::Pairing,
        ),
        (
            ui::AppState {
                machines: cards(),
                pairing: pairing(),
                ..ui::AppState::default()
            },
            ui::HomeLayout::Grid,
        ),
        (
            ui::AppState {
                problem: screen_problem(),
                ..ui::AppState::default()
            },
            ui::HomeLayout::Problem,
        ),
        (
            ui::AppState {
                problem: screen_problem(),
                machines: cards(),
                pairing: pairing(),
                ..ui::AppState::default()
            },
            ui::HomeLayout::Problem,
        ),
    ];
    for (state, expected) in cases {
        let shown = presented(state.clone(), Language::En);
        assert_eq!(shown.home(), expected, "{state:?}");
    }
}

#[test]
fn the_host_indicator_says_whether_the_visitor_views_or_controls() {
    let visitor = |role: wire::Role| ipc::CurrentSession {
        device_name: "iPad".to_owned(),
        user_name: "민수".to_owned(),
        role: role.into(),
        ..ipc::CurrentSession::default()
    };
    assert_eq!(
        session_activity(Language::Ko, &visitor(wire::Role::View)),
        "민수의 iPad에서 보는 중"
    );
    assert_eq!(
        session_activity(Language::Ko, &visitor(wire::Role::Control)),
        "민수의 iPad에서 조작 중"
    );
    assert_eq!(
        session_activity(Language::En, &visitor(wire::Role::Control)),
        "Controlled from 민수’s iPad"
    );
}

#[test]
fn approval_requests_say_who_asks_and_show_the_code_in_groups_of_three() {
    let shown = hosting(
        ipc::HostStatus {
            approval_requests: vec![request()],
            ..ipc::HostStatus::default()
        },
        Language::Ko,
    );
    assert_eq!(
        shown.approvals,
        [ui::HostApproval {
            title: "alice의 iPad에서 들어오려고 해요".to_owned(),
            code: Some(ui::ApprovalCode {
                grouped: "482 913".to_owned(),
                spoken: "승인 코드 4 8 2 9 1 3".to_owned(),
            }),
        }]
    );
}

#[test]
fn every_notice_has_a_title_and_approvals_carry_the_grouped_code() {
    let approval = noticed(ui::notice::Notice::ApprovalRequested(request()), Language::En);
    assert_eq!(approval, "alice’s iPad wants to connect · 482 913");
    let online = noticed(
        ui::notice::Notice::MachineOnline(ui::notice::MachineOnline {
            machine: "node-mini".to_owned(),
            name: "Mac mini".to_owned(),
        }),
        Language::En,
    );
    assert_eq!(online, "Mac mini is on");
    let files = noticed(
        ui::notice::Notice::TransferDone(ui::notice::TransferDone { session: 1, files: 3 }),
        Language::Ko,
    );
    assert_eq!(files, "파일 3개를 받았어요");
}

#[test]
fn notice_buttons_get_their_words_in_the_order_the_core_gave_them() {
    let texts = |language| -> Vec<String> {
        presented_notice(
            ui::Notice {
                notice: Some(ui::notice::Notice::ApprovalRequested(request())),
                actions: decisions(),
                ..ui::Notice::default()
            },
            language,
        )
        .actions
        .into_iter()
        .map(|action| action.text)
        .collect()
    };
    assert_eq!(texts(Language::En), ["Approve", "Deny"]);
    assert_eq!(texts(Language::Ko), ["승인", "거절"]);
}

#[test]
fn a_presented_notice_keeps_its_id_urgency_and_intents_but_not_what_its_words_were_made_from() {
    let given = ui::Notice {
        notice: Some(ui::notice::Notice::ApprovalRequested(request())),
        id: "approval-07".to_owned(),
        urgent: true,
        actions: decisions(),
        ..ui::Notice::default()
    };
    let shown = presented_notice(given.clone(), Language::En);
    assert_eq!(shown.notice, None);
    assert_eq!((shown.id.as_str(), shown.urgent), ("approval-07", true));
    assert!(shown.actions.iter().all(|action| action.label.is_empty()));
    assert_eq!(
        shown
            .actions
            .iter()
            .map(|action| &action.send)
            .collect::<Vec<_>>(),
        given
            .actions
            .iter()
            .map(|action| &action.send)
            .collect::<Vec<_>>()
    );
}

#[test]
fn setup_steps_have_words_and_a_button_only_with_an_action() {
    let step = |action: Option<ui::Intent>| ui::SetupItem {
        step: ipc::SetupStep::ScreenPermission.into(),
        action,
        ..ui::SetupItem::default()
    };
    let state = presented(
        ui::AppState {
            setup: Some(ui::Setup {
                ask_hosting: false,
                steps: vec![
                    step(Some(ui::Intent {
                        intent: Some(ui::intent::Intent::RunSetupStep(
                            ipc::SetupStep::ScreenPermission.into(),
                        )),
                    })),
                    step(None),
                ],
            }),
            ..ui::AppState::default()
        },
        Language::En,
    );
    let steps = state.setup.unwrap_or_default().steps;
    assert!(
        steps
            .iter()
            .all(|item| !item.title.is_empty() && !item.sentence.is_empty())
    );
    assert_ne!(steps[0].button, "");
    assert_eq!(steps[1].button, "");
}

#[test]
fn pairing_says_which_computer_it_is_checking() {
    let pairing = |checking| {
        presented(
            ui::AppState {
                pairing: Some(ui::Pairing {
                    name: "작업실".to_owned(),
                    checking,
                    problem: Some(problem(
                        Kind::HostUnreachable(()),
                        "problem.host_unreachable.action",
                    )),
                    ..ui::Pairing::default()
                }),
                ..ui::AppState::default()
            },
            Language::Ko,
        )
        .pairing
        .unwrap_or_default()
    };
    let checking = pairing(true);
    assert!(checking.status.contains("작업실"), "{}", checking.status);
    assert!(
        checking
            .problem
            .unwrap_or_default()
            .title
            .starts_with("작업실이 답하지 않아요")
    );
    assert_eq!(pairing(false).status, "");
}

#[test]
fn the_pass_names_the_language_it_wrote_in() {
    assert_eq!(presented(ui::AppState::default(), Language::Ko).language, "ko");
    assert_eq!(presented(ui::AppState::default(), Language::En).language, "en");
}

#[test]
fn korean_particles_follow_the_last_sound_of_the_name() {
    let table = [
        (
            "작업실",
            "작업실이 켜졌어요",
            "작업실이 꺼져 있거나",
            "작업실과의 연결이 끊겼어요",
        ),
        (
            "홈서버",
            "홈서버가 켜졌어요",
            "홈서버가 꺼져 있거나",
            "홈서버와의 연결이 끊겼어요",
        ),
        (
            "집",
            "집이 켜졌어요",
            "집이 꺼져 있거나",
            "집과의 연결이 끊겼어요",
        ),
        (
            "Mac mini",
            "Mac mini가 켜졌어요",
            "Mac mini가 꺼져 있거나",
            "Mac mini와의 연결이 끊겼어요",
        ),
        (
            "게임 PC 2",
            "게임 PC 2가 켜졌어요",
            "게임 PC 2가 꺼져 있거나",
            "게임 PC 2와의 연결이 끊겼어요",
        ),
    ];
    for (name, online, off, lost) in table {
        let notice = noticed(
            ui::notice::Notice::MachineOnline(ui::notice::MachineOnline {
                machine: "node".to_owned(),
                name: name.to_owned(),
            }),
            Language::Ko,
        );
        assert_eq!(notice, online);
        let faces = cards(
            vec![ui::Machine {
                problem: Some(problem(
                    Kind::BiometricUnsupported(()),
                    "problem.biometric_unsupported.action",
                )),
                ..named(name)
            }],
            Language::Ko,
        );
        assert!(faces[0].status.starts_with(name), "{}", faces[0].status);
        let state = presented(
            ui::AppState {
                machines: vec![ui::Machine {
                    problem: Some(problem(
                        Kind::HostOffline(ui::problem::HostOffline::default()),
                        "problem.host_offline.action",
                    )),
                    ending: Some(card_ending(
                        ui::end_cause::Cause::Problem(problem(
                            Kind::ConnectionLost(()),
                            "problem.connection_lost.action",
                        )),
                        "",
                        "problem.connection_lost.action",
                    )),
                    ..named(name)
                }],
                ..ui::AppState::default()
            },
            Language::Ko,
        );
        let title = state.machines[0]
            .problem
            .as_ref()
            .map_or_default(|problem| problem.title.clone());
        assert!(title.starts_with(off), "{title}");
        let cause = state.machines[0]
            .ending
            .clone()
            .and_then(|ending| ending.cause)
            .unwrap_or_default();
        assert_eq!(cause.title, lost);
    }
}

#[test]
fn a_card_leaves_the_person_out_when_their_device_already_names_them() {
    let table = [
        (
            "Alice Kim",
            "iPad",
            false,
            "Viewed from Alice Kim’s iPad",
            "Alice Kim의 iPad에서 보는 중",
        ),
        (
            "Alice Kim",
            "Alice’s iPhone",
            false,
            "Viewed from Alice’s iPhone",
            "Alice’s iPhone에서 보는 중",
        ),
        (
            "alice",
            "alices-iphone",
            false,
            "Viewed from alices-iphone",
            "alices-iphone에서 보는 중",
        ),
        ("", "iPad", false, "Viewed from iPad", "iPad에서 보는 중"),
        (
            "Alice",
            "iPad",
            true,
            "Viewed from your iPad",
            "내 iPad에서 보는 중",
        ),
        (
            "Alice",
            "Alice’s iPhone",
            true,
            "Viewed from Alice’s iPhone",
            "Alice’s iPhone에서 보는 중",
        ),
        (
            "민수",
            "민수의 iPad",
            false,
            "Viewed from 민수의 iPad",
            "민수의 iPad에서 보는 중",
        ),
    ];
    for (user, device, mine, english, korean) in table {
        let visited = ui::Machine {
            busy: Some(visiting(user, device, mine)),
            ..machine()
        };
        let statuses = [Language::En, Language::Ko]
            .map(|language| cards(vec![visited.clone()], language).remove(0).status);
        assert_eq!(statuses, [english, korean], "{user} / {device}");
    }
}

#[test]
fn every_sentence_about_a_visitor_leaves_them_out_when_their_device_names_them() {
    let state = |language| {
        presented(
            ui::AppState {
                machines: vec![with_problem(Kind::HostBusy(visiting(
                    "Alice Kim",
                    "Alice’s iPhone",
                    false,
                )))],
                host: Some(ipc::HostStatus {
                    current: Some(ipc::CurrentSession {
                        device_name: "Alice’s iPhone".to_owned(),
                        user_name: "Alice Kim".to_owned(),
                        role: wire::Role::Control.into(),
                        ..ipc::CurrentSession::default()
                    }),
                    approval_requests: vec![ipc::ApprovalRequest {
                        device_name: "민수의 iPad Pro".to_owned(),
                        user_name: "민수".to_owned(),
                        ..request()
                    }],
                    ..ipc::HostStatus::default()
                }),
                ..ui::AppState::default()
            },
            language,
        )
    };
    let sentences = |language| {
        let shown = state(language);
        let hosting = shown.hosting.unwrap_or_default();
        [
            shown.machines[0].problem.clone().unwrap_or_default().title,
            hosting.activity,
            hosting.approvals[0].title.clone(),
        ]
    };
    assert_eq!(
        sentences(Language::En),
        [
            "Being viewed from Alice’s iPhone",
            "Controlled from Alice’s iPhone",
            "민수의 iPad Pro wants to connect",
        ]
    );
    assert_eq!(
        sentences(Language::Ko),
        [
            "Alice’s iPhone에서 보는 중이에요",
            "Alice’s iPhone에서 조작 중",
            "민수의 iPad Pro에서 들어오려고 해요",
        ]
    );
    let asking = ui::notice::Notice::ApprovalRequested(ipc::ApprovalRequest {
        device_name: "alices-ipad".to_owned(),
        ..request()
    });
    assert_eq!(
        noticed(asking.clone(), Language::En),
        "alices-ipad wants to connect · 482 913"
    );
    assert_eq!(
        noticed(asking, Language::Ko),
        "alices-ipad에서 들어오려고 해요 · 482 913"
    );
}

fn leftover_inputs(state: &ui::AppState) -> Vec<&'static str> {
    let mut found = Vec::new();
    let problems = state
        .problem
        .iter()
        .chain(
            state
                .machines
                .iter()
                .filter_map(|machine| machine.problem.as_ref()),
        )
        .chain(
            state
                .sessions
                .iter()
                .filter_map(|session| session.notice.as_ref()),
        )
        .chain(
            state
                .pairing
                .iter()
                .filter_map(|pairing| pairing.problem.as_ref()),
        );
    for problem in problems {
        found.extend(problem.problem.is_some().then_some("problem kind"));
        found.extend(labelled(problem.remedy.as_ref()).then_some("problem remedy label"));
    }
    for machine in &state.machines {
        found.extend((machine.os != 0).then_some("machine os"));
        found.extend(machine.status.is_some().then_some("machine status"));
        found.extend(machine.busy.is_some().then_some("machine busy"));
        if let Some(cause) = machine.ending.as_ref().and_then(|ending| ending.cause.as_ref()) {
            found.extend(end_inputs(
                cause,
                ["card end cause", "card end device", "card end remedy label"],
            ));
        }
    }
    for hidden in &state.hidden_machines {
        found.extend(hidden.hint.is_some().then_some("hidden hint"));
        found.extend(labelled(hidden.remedy.as_ref()).then_some("hidden remedy label"));
    }
    for session in &state.sessions {
        found.extend(session_inputs(session));
    }
    if let Some(pairing) = &state.pairing {
        found.extend((!pairing.name.is_empty()).then_some("pairing name"));
    }
    if let Some(host) = &state.host {
        found.extend((host.readiness != 0).then_some("host readiness"));
        found.extend(host.current.is_some().then_some("host current"));
        found.extend(
            host.approval_requests
                .iter()
                .any(|request| {
                    *request
                        != ipc::ApprovalRequest {
                            key_sha256: request.key_sha256.clone(),
                            ..ipc::ApprovalRequest::default()
                        }
                })
                .then_some("approval request"),
        );
    }
    found
}

fn session_inputs(session: &ui::SessionView) -> Vec<&'static str> {
    let mut found = Vec::new();
    found.extend((session.role != 0).then_some("session role"));
    found.extend((session.path != 0).then_some("session path"));
    found.extend((!session.incoming_files.is_empty()).then_some("incoming files"));
    found.extend(session.stats.is_some().then_some("session stats"));
    found.extend(
        session
            .transfers
            .iter()
            .any(|transfer| {
                transfer.incoming
                    || !transfer.name.is_empty()
                    || transfer.done_bytes + transfer.total_bytes > 0
            })
            .then_some("transfer data"),
    );
    match session.phase.as_ref().and_then(|phase| phase.phase.as_ref()) {
        Some(Phase::AwaitingApproval(approval)) => {
            found.extend((!approval.code.is_empty()).then_some("approval code"));
        }
        Some(Phase::AwaitingTakeOver(busy)) => {
            found.extend((*busy != wire::Busy::default()).then_some("take over busy"));
        }
        _ => {}
    }
    found
}

fn end_inputs(cause: &ui::EndCause, [kind, device, label]: [&'static str; 3]) -> Vec<&'static str> {
    let mut found = Vec::new();
    found.extend(cause.cause.is_some().then_some(kind));
    found.extend((!cause.by_device.is_empty()).then_some(device));
    found.extend(labelled(cause.remedy.as_ref()).then_some(label));
    found
}

fn labelled(remedy: Option<&ui::Remedy>) -> bool {
    remedy.is_some_and(|remedy| !remedy.label.is_empty())
}

#[test]
fn the_pass_clears_every_value_that_only_feeds_the_words() {
    for language in [Language::En, Language::Ko] {
        for state in every_state() {
            let shown = presented(state, language);
            assert_eq!(leftover_inputs(&shown), Vec::<&str>::new());
        }
    }
}

#[test]
fn every_kind_of_input_is_there_before_the_pass() {
    let found: BTreeSet<&str> = every_state().iter().flat_map(leftover_inputs).collect();
    let expected = BTreeSet::from([
        "problem kind",
        "problem remedy label",
        "machine os",
        "machine status",
        "machine busy",
        "card end cause",
        "card end device",
        "card end remedy label",
        "hidden hint",
        "hidden remedy label",
        "session role",
        "session path",
        "incoming files",
        "session stats",
        "transfer data",
        "approval code",
        "take over busy",
        "pairing name",
        "host readiness",
        "host current",
        "approval request",
    ]);
    assert_eq!(found, expected);
}

#[test]
fn the_pass_keeps_what_shells_act_on() {
    let keyboard = ui::KeyboardPrefs {
        swap_command_control: true,
        caps_lock_switches_input: true,
    };
    let device = ipc::ApprovedDevice {
        key_sha256: vec![1; 32].into(),
        device_name: "iPhone".to_owned(),
        user_name: "alice".to_owned(),
        approved_unix_s: 9,
    };
    let card = ui::Machine {
        thumbnail_path: "/cache/mini.png".to_owned(),
        thumbnail_version: 2,
        input_pulse: 5,
        primary_action: Some(ui::Intent::default()),
        menu: Some(ui::CardMenu {
            view_only: Some(ui::Intent::default()),
            ..ui::CardMenu::default()
        }),
        ..machine()
    };
    let running = ui::SessionView {
        id: 3,
        machine: machine().id,
        keyboard: Some(keyboard),
        full_keyboard: true,
        ctrl_alt_del: true,
        transfers: vec![ui::Transfer {
            id: 8,
            ..transfer(false, 0, 10, wire::FileRefusal::NoSpace)
        }],
        close: Some(ui::Intent {
            intent: Some(ui::intent::Intent::Disconnect(3)),
        }),
        capture: ui::InputCapture::FullKeyboard.into(),
        ..session(wire::Role::Control, 2, 2)
    };
    let host = ipc::HostStatus {
        enabled: true,
        current: Some(ipc::CurrentSession::default()),
        approved_devices: vec![device.clone()],
        approval_requests: vec![request()],
        pairing_url: "openremote://pair?n=Mac%20mini".to_owned(),
        ..ipc::HostStatus::default()
    };
    let shown = presented(
        ui::AppState {
            machines: vec![card.clone()],
            sessions: vec![running.clone()],
            host: Some(host),
            ..ui::AppState::default()
        },
        Language::En,
    );
    let kept = &shown.machines[0];
    assert_eq!(
        (
            &kept.id,
            &kept.name,
            &kept.thumbnail_path,
            kept.thumbnail_version,
            kept.input_pulse
        ),
        (&card.id, &card.name, &card.thumbnail_path, 2, 5)
    );
    assert_eq!(
        (&kept.primary_action, &kept.menu),
        (&card.primary_action, &card.menu)
    );
    let session = &shown.sessions[0];
    assert_eq!(
        (
            session.id,
            &session.machine,
            &session.displays,
            session.active_display
        ),
        (3, &running.machine, &running.displays, 2)
    );
    assert_eq!(
        (session.keyboard, session.full_keyboard, session.ctrl_alt_del),
        (Some(keyboard), true, true)
    );
    assert_eq!(
        (&session.close, session.capture()),
        (&running.close, ui::InputCapture::FullKeyboard)
    );
    assert_eq!(
        session
            .transfers
            .iter()
            .map(|transfer| (transfer.id, transfer.refusal()))
            .collect::<Vec<_>>(),
        [(8, wire::FileRefusal::NoSpace)]
    );
    let host = shown.host.unwrap_or_default();
    assert!(host.enabled);
    assert_eq!(host.approved_devices, [device]);
    assert_eq!(host.approval_requests[0].key_sha256, request().key_sha256);
    assert_eq!(host.pairing_url, "openremote://pair?n=Mac%20mini");
}

fn every_problem() -> Vec<Kind> {
    vec![
        Kind::TailscaleNotInstalled(()),
        Kind::TailscaleStopped(()),
        Kind::TailscaleNeedsLogin(()),
        Kind::HostOffline(ui::problem::HostOffline::default()),
        Kind::UnattendedRequired(()),
        Kind::NotAllowed(hint(ui::deny_hint::Hint::HostTagged(
            ui::deny_hint::HostTagged::default(),
        ))),
        Kind::NotAllowed(hint(ui::deny_hint::Hint::OtherOwner("bob".to_owned()))),
        Kind::NotAllowed(hint(ui::deny_hint::Hint::Unknown(()))),
        Kind::HostDisabled(()),
        Kind::HostKeyChanged(()),
        Kind::UpdateRequired(ui::Side::Viewer.into()),
        Kind::UpdateRequired(ui::Side::Host.into()),
        Kind::HostBusy(busy("alice", wire::Role::View, false)),
        Kind::HostBusy(busy("", wire::Role::View, false)),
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

fn every_machine() -> Vec<ui::Machine> {
    let mut machines: Vec<ui::Machine> = every_problem().into_iter().map(with_problem).collect();
    machines.push(ui::Machine {
        problem: Some(problem(
            Kind::LockedUnviewable(()),
            "problem.locked_unviewable.action_linux",
        )),
        os: wire::Os::Linux.into(),
        ..machine()
    });
    for elapsed in [0, 0, 60, 120, 3_600, 7_200, 86_400, 172_800] {
        let seen = if elapsed == 0 { 0 } else { NOW - elapsed };
        machines.push(ui::Machine {
            status: Some(offline(seen)),
            ..machine()
        });
    }
    machines.push(ui::Machine {
        status: Some(offline(NOW)),
        ..machine()
    });
    for path in [ui::Path::Direct, ui::Path::PeerRelay, ui::Path::Derp] {
        machines.push(ui::Machine {
            status: Some(online(path, 20)),
            ..machine()
        });
    }
    for reason in [
        wire::EndReason::TakenOver,
        wire::EndReason::HostEnded,
        wire::EndReason::HostDisabled,
        wire::EndReason::AccessRevoked,
        wire::EndReason::CaptureLost,
        wire::EndReason::HostShuttingDown,
    ] {
        let key = crate::keys::end_key(reason).unwrap_or_default();
        machines.push(ui::Machine {
            ending: Some(card_ending(
                ui::end_cause::Cause::Reason(reason.into()),
                "iPad",
                &format!("{key}.action"),
            )),
            ..machine()
        });
    }
    for os in [
        wire::Os::Ios,
        wire::Os::Ipados,
        wire::Os::Windows,
        wire::Os::Linux,
    ] {
        machines.push(ui::Machine {
            os: os.into(),
            status: Some(ui::MachineStatus {
                status: Some(ui::machine_status::Status::Checking(())),
            }),
            ..machine()
        });
    }
    for (user, role, mine) in [
        ("alice", wire::Role::View, false),
        ("alice", wire::Role::Control, false),
        ("alice", wire::Role::View, true),
        ("alice", wire::Role::Control, true),
        ("", wire::Role::View, false),
        ("", wire::Role::Control, false),
    ] {
        machines.push(ui::Machine {
            busy: Some(busy(user, role, mine)),
            ..machine()
        });
    }
    machines
}

fn every_session() -> Vec<ui::SessionView> {
    let phases = [
        phase(Phase::Starting(())),
        phase(Phase::Authenticating(())),
        phase(Phase::AwaitingApproval(ui::session_phase::AwaitingApproval {
            code: "482913".to_owned(),
        })),
        phase(Phase::AwaitingTakeOver(busy("alice", wire::Role::View, true))),
        phase(Phase::Streaming(())),
        phase(Phase::Reconnecting(())),
    ];
    let mut sessions: Vec<ui::SessionView> = phases
        .into_iter()
        .map(|phase| ui::SessionView {
            phase: Some(phase),
            ..ui::SessionView::default()
        })
        .collect();
    for (path, codec) in [
        (ui::Path::Direct, wire::Codec::H264),
        (ui::Path::PeerRelay, wire::Codec::Hevc),
        (ui::Path::Derp, wire::Codec::H264),
    ] {
        sessions.push(ui::SessionView {
            path: path.into(),
            stats: Some(ui::SessionStats {
                codec: codec.into(),
                pixel_size: Some(wire::Size {
                    width: 1920,
                    height: 1080,
                }),
                latency: Some(ui::LatencySplit::default()),
                ..ui::SessionStats::default()
            }),
            ..ui::SessionView::default()
        });
    }
    let files = [0, 1, 999, 1_500, 1_500_000, 1_500_000_000]
        .into_iter()
        .map(|size| wire::FileEntry {
            path: "a/b.bin".to_owned(),
            size,
            directory: false,
        })
        .collect();
    let transfers = [
        (false, wire::FileRefusal::Unspecified),
        (true, wire::FileRefusal::Unspecified),
        (false, wire::FileRefusal::NotAllowed),
        (false, wire::FileRefusal::NoSpace),
        (false, wire::FileRefusal::InvalidName),
        (false, wire::FileRefusal::Unavailable),
    ]
    .into_iter()
    .map(|(incoming, refusal)| ui::Transfer {
        incoming,
        name: "b.bin".to_owned(),
        total_bytes: 2,
        refusal: refusal.into(),
        ..ui::Transfer::default()
    })
    .collect();
    sessions.push(ui::SessionView {
        incoming_files: files,
        transfers,
        ..session(wire::Role::Control, 2, 2)
    });
    sessions.push(session(wire::Role::Control, 1, 1));
    sessions.push(ui::SessionView {
        incoming_files: Vec::new(),
        ..session(wire::Role::Control, 1, 1)
    });
    for incoming in [[false].as_slice(), &[true], &[false, false], &[true, true]] {
        sessions.push(ui::SessionView {
            transfers: incoming.iter().copied().map(moving).collect(),
            ..ui::SessionView::default()
        });
    }
    sessions
        .into_iter()
        .map(|session| ui::SessionView {
            machine: machine().id,
            ..session
        })
        .collect()
}

fn every_host() -> Vec<ipc::HostStatus> {
    let mut hosts: Vec<ipc::HostStatus> = (1..=5)
        .map(|readiness| ipc::HostStatus {
            enabled: true,
            readiness,
            current: Some(ipc::CurrentSession {
                device_name: "iPad".to_owned(),
                user_name: "alice".to_owned(),
                ..ipc::CurrentSession::default()
            }),
            approval_requests: vec![
                request(),
                ipc::ApprovalRequest {
                    user_name: String::new(),
                    ..request()
                },
            ],
            ..ipc::HostStatus::default()
        })
        .collect();
    hosts.push(ipc::HostStatus::default());
    hosts
}

fn every_state() -> Vec<ui::AppState> {
    let steps = (1..=7)
        .flat_map(|step| (0..=3).map(move |input_access| (step, input_access)))
        .filter(|&(step, input_access)| {
            input_access == 0 || step == i32::from(ipc::SetupStep::InputPermission)
        })
        .map(|(step, input_access)| ui::SetupItem {
            step,
            input_access,
            action: Some(ui::Intent::default()),
            ..ui::SetupItem::default()
        })
        .collect();
    let mut states: Vec<ui::AppState> = every_host()
        .into_iter()
        .map(|host| ui::AppState {
            host: Some(host),
            ..ui::AppState::default()
        })
        .collect();
    states.push(ui::AppState {
        problem: Some(problem(
            Kind::TailscaleStopped(()),
            "problem.tailscale_stopped.action",
        )),
        machines: every_machine(),
        hidden_machines: [
            Some(ui::deny_hint::Hint::HostTagged(
                ui::deny_hint::HostTagged::default(),
            )),
            Some(ui::deny_hint::Hint::OtherOwner("bob".to_owned())),
            None,
        ]
        .into_iter()
        .map(|shown| ui::HiddenMachine {
            name: "Studio PC".to_owned(),
            hint: shown.map(hint),
            remedy: Some(remedy("problem.not_allowed.unknown.action")),
            ..ui::HiddenMachine::default()
        })
        .collect(),
        sessions: every_session(),
        setup: Some(ui::Setup {
            ask_hosting: true,
            steps,
        }),
        pairing: Some(ui::Pairing {
            name: "Mac mini".to_owned(),
            checking: true,
            ..ui::Pairing::default()
        }),
        ..ui::AppState::default()
    });
    states.extend(GUIDES.map(|key| ui::AppState {
        guide: Some(ui::Guide {
            key: key.to_owned(),
            ..ui::Guide::default()
        }),
        ..ui::AppState::default()
    }));
    states
}

const GUIDES: [&str; 14] = [
    "problem.tailscale_stopped",
    "problem.tailscale_needs_login",
    "problem.not_allowed.other_owner",
    "problem.not_allowed.unknown",
    "problem.host_disabled",
    "problem.update_required.host",
    "problem.permission_missing.screen",
    "problem.permission_missing.input",
    "problem.locked_unviewable",
    "problem.host_needs_consent",
    "problem.no_usable_codec",
    "problem.relayed",
    "problem.host_not_manageable",
    "end.access_revoked",
];

fn every_notice() -> Vec<ui::Notice> {
    let approval = |request| ui::Notice {
        notice: Some(ui::notice::Notice::ApprovalRequested(request)),
        actions: decisions(),
        ..ui::Notice::default()
    };
    let plain = |kind| ui::Notice {
        notice: Some(kind),
        ..ui::Notice::default()
    };
    vec![
        plain(ui::notice::Notice::MachineOnline(
            ui::notice::MachineOnline::default(),
        )),
        approval(request()),
        approval(ipc::ApprovalRequest {
            user_name: String::new(),
            ..request()
        }),
        plain(ui::notice::Notice::TransferDone(
            ui::notice::TransferDone::default(),
        )),
    ]
}

fn pass_keys(strings: &str) -> BTreeSet<String> {
    let table: toml::Table = strings.parse().unwrap_or_default();
    let mut keys = BTreeSet::new();
    flatten("", &table, &mut keys);
    keys.into_iter()
        .filter(|key| PASS_KEYS.iter().any(|prefix| key.starts_with(prefix)))
        .filter(|key| !SHELL_KEYS.contains(&key.as_str()))
        .filter(|key| !key.ends_with(".silent"))
        .collect()
}

fn flatten(prefix: &str, table: &toml::Table, keys: &mut BTreeSet<String>) {
    for (name, value) in table {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        match value {
            toml::Value::Table(inner) => flatten(&key, inner, keys),
            _ => {
                keys.insert(key);
            }
        }
    }
}

#[test]
fn every_key_the_pass_can_produce_is_produced_in_both_languages() {
    for (language, strings) in STRINGS {
        for state in every_state() {
            presented(state, language);
        }
        for notice in every_notice() {
            presented_notice(notice, language);
        }
        for role in [wire::Role::View, wire::Role::Control] {
            session_activity(
                language,
                &ipc::CurrentSession {
                    role: role.into(),
                    ..ipc::CurrentSession::default()
                },
            );
        }
        let reached = reached::take(language);
        let unreached: Vec<String> = pass_keys(strings).difference(&reached).cloned().collect();
        assert!(unreached.is_empty(), "{language:?} never produced {unreached:?}");
    }
    assert!(reached::missing().is_empty(), "{:?}", reached::missing());
}
