use std::time::Duration;

use openremote_auth::{Fingerprint, approval_code};
use openremote_media::PermissionKind;
use openremote_proto::datagram::{
    CursorPosition, FragmentHeader, FrameFlags, HostDatagram, HostPayload, VideoFragment,
};
use openremote_testkit::{FakeClock, Harness};

use super::*;
use crate::link::ConnectFailure;
use crate::link::fixtures::viewer;
use crate::problem::Side;

const NODE: &str = "nFakeHost1CNTRL";
type Msg = wire::client_message::Msg;
type Server = wire::server_message::Msg;

fn config(biometric: bool) -> SessionConfig {
    let mut record = HostRecord::new(NODE);
    record.last_display = 2;
    let mut viewer = viewer(biometric);
    viewer.os = wire::Os::Macos;
    SessionConfig {
        record,
        identity: IdentitySource::LocalApi,
        viewer,
    }
}

fn harness(config: SessionConfig) -> Harness<Session> {
    Harness::new(Session::new(config), FakeClock::starting_at(0), |_| {
        SessionEvent::Timer
    })
}

fn plain(actions: Vec<(u64, SessionAction)>) -> Vec<SessionAction> {
    actions.into_iter().map(|(_, action)| action).collect()
}

fn connects(actions: &[SessionAction]) -> Vec<LinkId> {
    actions
        .iter()
        .filter_map(|action| match action {
            SessionAction::Connect { link, .. } => Some(*link),
            _ => None,
        })
        .collect()
}

fn link_of(actions: &[SessionAction]) -> LinkId {
    *connects(actions).last().expect("a connect action")
}

fn sent(actions: &[SessionAction]) -> Vec<Msg> {
    actions
        .iter()
        .filter_map(|action| match action {
            SessionAction::Send { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn names(messages: &[Msg]) -> Vec<&'static str> {
    messages
        .iter()
        .map(|message| match message {
            Msg::Hello(_) => "Hello",
            Msg::Start(_) => "Start",
            Msg::Configure(_) => "Configure",
            Msg::KeyframeRequest(_) => "KeyframeRequest",
            Msg::ViewerReport(_) => "ViewerReport",
            Msg::ClipboardOffer(_) => "ClipboardOffer",
            Msg::FileOffer(_) => "FileOffer",
            Msg::DirectoryRequest(_) => "DirectoryRequest",
            Msg::Goodbye(_) => "Goodbye",
        })
        .collect()
}

fn phases(actions: &[SessionAction]) -> Vec<Phase> {
    actions
        .iter()
        .filter_map(|action| match action {
            SessionAction::Update(Update::Phase(phase)) => Some(phase.clone()),
            _ => None,
        })
        .collect()
}

fn hello(actions: &[SessionAction]) -> wire::Hello {
    sent(actions)
        .into_iter()
        .find_map(|message| match message {
            Msg::Hello(hello) => Some(hello),
            _ => None,
        })
        .expect("a hello")
}

fn start_message(actions: &[SessionAction]) -> wire::Start {
    sent(actions)
        .into_iter()
        .find_map(|message| match message {
            Msg::Start(start) => Some(start),
            _ => None,
        })
        .expect("a start")
}

fn welcome() -> wire::Welcome {
    wire::Welcome {
        host_name: "Mac mini".into(),
        host_os: wire::Os::Macos as i32,
        stable_node_id: NODE.into(),
        role: wire::Role::Control as i32,
        features: vec![
            wire::Feature::Audio as i32,
            wire::Feature::ClipboardRich as i32,
            wire::Feature::Files as i32,
        ],
        ..wire::Welcome::default()
    }
}

fn biometric_welcome(approved: bool) -> wire::Welcome {
    wire::Welcome {
        biometric_required: true,
        biometric_approved: approved,
        ..welcome()
    }
}

fn control(link: LinkId, message: Server) -> SessionEvent {
    SessionEvent::Control { link, message }
}

fn connected(link: LinkId) -> SessionEvent {
    SessionEvent::Connected {
        link,
        fingerprint: Some(Fingerprint([9; 32])),
    }
}

fn session_started(token: u8) -> Server {
    Server::SessionStarted(wire::SessionStarted {
        session_id: Bytes::from_static(b"session"),
        resume_token: Bytes::from(vec![token; 32]),
        role: wire::Role::Control as i32,
    })
}

fn refused(reason: wire::StartRefusedReason) -> Server {
    Server::StartRefused(wire::StartRefused {
        reason: reason as i32,
        busy: None,
        permission: 0,
    })
}

fn stream_started(epoch: u32) -> Server {
    Server::StreamStarted(wire::StreamStarted {
        epoch,
        display_id: 2,
        codec: wire::Codec::Hevc as i32,
        chroma: wire::Chroma::Chroma420 as i32,
        bit_depth: 8,
        pixel_size: Some(wire::Size {
            width: 1920,
            height: 1080,
        }),
        max_fps: 60,
        ..wire::StreamStarted::default()
    })
}

fn streaming(harness: &mut Harness<Session>) -> LinkId {
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    harness.feed(connected(link));
    harness.feed(control(link, Server::Welcome(welcome())));
    harness.feed(control(link, session_started(1)));
    harness.feed(control(link, stream_started(1)));
    link
}

fn ended(problem: Problem) -> Phase {
    Phase::Ended(EndCause::Problem(problem))
}

#[test]
fn idle_preconnects_and_becomes_ready_on_welcome() {
    let mut harness = harness(config(false));
    let actions = harness.feed(SessionEvent::Command(Command::Preconnect));
    assert_eq!(phases(&actions), [Phase::Preconnecting]);
    let link = link_of(&actions);
    let actions = harness.feed(connected(link));
    let hello = hello(&actions);
    assert_eq!(hello.purpose, wire::Purpose::Session as i32);
    assert_eq!(hello.prepare_display_id, 2);
    assert_eq!(names(&sent(&actions)), ["Hello"]);
    let actions = harness.feed(control(link, Server::Welcome(welcome())));
    assert_eq!(phases(&actions), [Phase::Ready]);
}

#[test]
fn a_preconnection_closes_ten_seconds_after_focus_leaves() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(connected(link));
    harness.feed(control(link, Server::Welcome(welcome())));
    harness.feed(SessionEvent::Command(Command::FocusLeft));
    assert_eq!(plain(harness.advance(Duration::from_millis(9_999))), []);
    let actions = plain(harness.advance(Duration::from_millis(1)));
    assert_eq!(actions[0], SessionAction::Close { link });
    assert_eq!(phases(&actions), [Phase::Idle { problem: None }]);
}

#[test]
fn focus_returning_keeps_the_preconnection_open() {
    let mut harness = harness(config(false));
    harness.feed(SessionEvent::Command(Command::Preconnect));
    harness.feed(SessionEvent::Command(Command::FocusLeft));
    harness.advance(Duration::from_secs(5));
    harness.feed(SessionEvent::Command(Command::Preconnect));
    assert_eq!(plain(harness.advance(Duration::from_secs(20))), []);
    assert_eq!(harness.machine().phase(), &Phase::Preconnecting);
}

#[test]
fn a_failed_preconnection_returns_to_idle_with_the_problem() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    let actions = harness.feed(SessionEvent::ConnectFailed {
        link,
        failure: ConnectFailure::TimedOut,
    });
    assert_eq!(
        phases(&actions),
        [Phase::Idle {
            problem: Some(Problem::HostOffline)
        }]
    );
}

#[test]
fn a_rejected_preconnection_keeps_the_classification_on_the_card() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(connected(link));
    let reject = Server::Reject(wire::Reject {
        reason: wire::RejectReason::NotAllowed as i32,
    });
    let actions = harness.feed(control(link, reject));
    assert_eq!(
        phases(&actions),
        [Phase::Idle {
            problem: Some(Problem::NotAllowed)
        }]
    );
    assert!(actions.contains(&SessionAction::Close { link }));
}

#[test]
fn starting_from_idle_sends_hello_and_start_in_one_flight() {
    let mut harness = harness(config(false));
    let actions = harness.feed(SessionEvent::Command(Command::Start { view_only: false }));
    assert_eq!(phases(&actions), [Phase::Starting]);
    let link = link_of(&actions);
    let actions = harness.feed(connected(link));
    assert_eq!(names(&sent(&actions)), ["Hello", "Start"]);
    let start = start_message(&actions);
    assert!(!start.take_over && start.biometric_signature.is_empty());
    assert_eq!(start.configure.map(|configure| configure.display_id), Some(2));
    harness.feed(control(link, Server::Welcome(welcome())));
    let actions = harness.feed(control(link, session_started(1)));
    assert_eq!(phases(&actions), [Phase::Streaming]);
    assert!(actions.contains(&SessionAction::OpenInput { link }));
    assert!(actions.contains(&SessionAction::Update(Update::Started { role: Role::Control })));
}

#[test]
fn starting_while_ready_sends_only_start() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(connected(link));
    harness.feed(control(link, Server::Welcome(welcome())));
    let actions = harness.feed(SessionEvent::Command(Command::Start { view_only: false }));
    assert_eq!(phases(&actions), [Phase::Starting]);
    assert_eq!(names(&sent(&actions)), ["Start"]);
    assert_eq!(connects(&actions), []);
}

#[test]
fn starting_during_a_preconnect_handshake_bundles_start_with_hello() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(SessionEvent::Command(Command::Start { view_only: false }));
    assert_eq!(names(&sent(&harness.feed(connected(link)))), ["Hello", "Start"]);
}

#[test]
fn a_host_known_to_need_biometrics_gets_a_signed_start_after_welcome() {
    let mut cfg = config(true);
    cfg.record.biometric_required = true;
    let mut harness = harness(cfg);
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    assert_eq!(names(&sent(&harness.feed(connected(link)))), ["Hello"]);
    let actions = harness.feed(control(link, Server::Welcome(biometric_welcome(true))));
    assert_eq!(phases(&actions), [Phase::Authenticating]);
    assert!(actions.contains(&SessionAction::Sign { link }));
    let actions = harness.feed(SessionEvent::Signed {
        link,
        result: Ok(Bytes::from_static(b"signature")),
    });
    assert_eq!(phases(&actions), [Phase::Starting]);
    assert_eq!(
        start_message(&actions).biometric_signature,
        Bytes::from_static(b"signature")
    );
}

#[test]
fn biometric_required_refusal_authenticates_when_this_device_has_a_key() {
    let mut harness = harness(config(true));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    harness.feed(connected(link));
    harness.feed(control(link, Server::Welcome(welcome())));
    let actions = harness.feed(control(
        link,
        refused(wire::StartRefusedReason::BiometricRequired),
    ));
    assert_eq!(phases(&actions), [Phase::Authenticating]);
    assert!(actions.contains(&SessionAction::Sign { link }));
    assert!(actions.iter().any(|action| matches!(
        action,
        SessionAction::Update(Update::Remember(record)) if record.biometric_required
    )));
}

#[test]
fn biometric_required_without_a_key_ends_before_sending_start() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(connected(link));
    harness.feed(control(link, Server::Welcome(biometric_welcome(false))));
    let actions = harness.feed(SessionEvent::Command(Command::Start { view_only: false }));
    assert_eq!(names(&sent(&actions)), Vec::<&str>::new());
    assert_eq!(
        phases(&actions),
        [Phase::Starting, ended(Problem::BiometricUnsupported)]
    );
}

#[test]
fn biometric_required_refusal_without_a_key_ends_as_unsupported() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    harness.feed(connected(link));
    let actions = harness.feed(control(
        link,
        refused(wire::StartRefusedReason::BiometricRequired),
    ));
    assert_eq!(phases(&actions), [ended(Problem::BiometricUnsupported)]);
}

fn awaiting_approval(harness: &mut Harness<Session>) -> LinkId {
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    assert_eq!(names(&sent(&harness.feed(connected(link)))), ["Hello", "Start"]);
    let actions = harness.feed(control(link, Server::Welcome(biometric_welcome(false))));
    assert_eq!(names(&sent(&actions)), Vec::<&str>::new());
    let actions = harness.feed(control(
        link,
        refused(wire::StartRefusedReason::BiometricNotApproved),
    ));
    let key = viewer(true).biometric_public_key.unwrap();
    assert_eq!(
        phases(&actions),
        [Phase::AwaitingApproval {
            code: approval_code(NODE, &key)
        }]
    );
    link
}

#[test]
fn an_unapproved_key_waits_for_approval_with_the_shared_code_then_authenticates() {
    let mut harness = harness(config(true));
    let link = awaiting_approval(&mut harness);
    let decided = Server::ApprovalDecided(wire::ApprovalDecided {
        outcome: wire::ApprovalOutcome::Approved as i32,
    });
    let actions = harness.feed(control(link, decided));
    assert_eq!(phases(&actions), [Phase::Authenticating]);
    assert!(actions.contains(&SessionAction::Sign { link }));
}

#[test]
fn a_denied_or_expired_approval_ends_with_that_problem() {
    for (outcome, problem) in [
        (wire::ApprovalOutcome::Denied, Problem::ApprovalDenied),
        (wire::ApprovalOutcome::Expired, Problem::ApprovalExpired),
    ] {
        let mut harness = harness(config(true));
        let link = awaiting_approval(&mut harness);
        let decided = Server::ApprovalDecided(wire::ApprovalDecided {
            outcome: outcome as i32,
        });
        assert_eq!(phases(&harness.feed(control(link, decided))), [ended(problem)]);
    }
}

#[test]
fn a_busy_host_offers_take_over_and_take_over_restarts() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    harness.feed(connected(link));
    let busy = wire::Busy {
        device_name: "MacBook".into(),
        can_take_over: true,
        ..wire::Busy::default()
    };
    let refusal = Server::StartRefused(wire::StartRefused {
        reason: wire::StartRefusedReason::Busy as i32,
        busy: Some(busy.clone()),
        permission: 0,
    });
    let actions = harness.feed(control(link, refusal));
    assert_eq!(phases(&actions), [Phase::AwaitingTakeOver { busy }]);
    let actions = harness.feed(SessionEvent::Command(Command::TakeOver));
    assert_eq!(phases(&actions), [Phase::Starting]);
    assert!(start_message(&actions).take_over);
}

#[test]
fn a_busy_host_that_cannot_be_taken_over_ends_the_start() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    harness.feed(connected(link));
    let busy = wire::Busy {
        device_name: "Office PC".into(),
        ..wire::Busy::default()
    };
    let refusal = Server::StartRefused(wire::StartRefused {
        reason: wire::StartRefusedReason::Busy as i32,
        busy: Some(busy.clone()),
        permission: 0,
    });
    assert_eq!(
        phases(&harness.feed(control(link, refusal))),
        [ended(Problem::HostBusy(busy))]
    );
}

type Refusing = dyn Fn(LinkId) -> SessionEvent;

#[test]
fn other_refusals_rejects_handshake_failures_and_pin_mismatches_end_the_start() {
    let cases: Vec<(Box<Refusing>, Problem)> = vec![
        (
            Box::new(|link| control(link, refused(wire::StartRefusedReason::LockedUnviewable))),
            Problem::LockedUnviewable,
        ),
        (
            Box::new(|link| {
                control(
                    link,
                    Server::StartRefused(wire::StartRefused {
                        reason: wire::StartRefusedReason::PermissionMissing as i32,
                        busy: None,
                        permission: wire::PermissionKind::Screen as i32,
                    }),
                )
            }),
            Problem::PermissionMissing(PermissionKind::Screen),
        ),
        (
            Box::new(|link| {
                control(
                    link,
                    Server::Reject(wire::Reject {
                        reason: wire::RejectReason::HostDisabled as i32,
                    }),
                )
            }),
            Problem::HostDisabled,
        ),
        (
            Box::new(|link| SessionEvent::ConnectFailed {
                link,
                failure: ConnectFailure::TimedOut,
            }),
            Problem::HostOffline,
        ),
        (
            Box::new(|link| SessionEvent::ConnectFailed {
                link,
                failure: ConnectFailure::PinRejected,
            }),
            Problem::HostKeyChanged,
        ),
    ];
    for (event, problem) in cases {
        let mut harness = harness(config(false));
        let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
        harness.feed(connected(link));
        let actions = harness.feed(event(link));
        assert_eq!(phases(&actions), [ended(problem)]);
    }
}

#[test]
fn canceling_while_waiting_ends_quietly() {
    let mut approval = harness(config(true));
    let link = awaiting_approval(&mut approval);
    let actions = approval.feed(SessionEvent::Command(Command::Cancel));
    assert_eq!(phases(&actions), [Phase::Ended(EndCause::quiet())]);
    assert!(actions.contains(&SessionAction::Close { link }));

    let mut signing = harness(config(true));
    let link = link_of(&signing.feed(SessionEvent::Command(Command::Start { view_only: false })));
    signing.feed(connected(link));
    signing.feed(control(
        link,
        refused(wire::StartRefusedReason::BiometricRequired),
    ));
    let actions = signing.feed(SessionEvent::Signed {
        link,
        result: Err(SignFailure::Canceled),
    });
    assert_eq!(phases(&actions), [Phase::Ended(EndCause::quiet())]);
}

#[test]
fn losing_the_connection_while_waiting_starts_again_on_a_new_connection() {
    let mut harness = harness(config(true));
    let first = awaiting_approval(&mut harness);
    let actions = harness.feed(SessionEvent::Disconnected { link: first });
    assert_eq!(phases(&actions), [Phase::Starting]);
    let second = link_of(&actions);
    assert_ne!(first, second);
    let actions = harness.feed(connected(second));
    assert_eq!(names(&sent(&actions)), ["Hello"]);
    let actions = harness.feed(control(second, Server::Welcome(biometric_welcome(true))));
    assert_eq!(phases(&actions), [Phase::Authenticating]);
}

#[test]
fn streaming_ends_with_the_host_reason() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let actions = harness.feed(control(
        link,
        Server::Ended(wire::Ended {
            reason: wire::EndReason::TakenOver as i32,
            by_device: "iPad".into(),
        }),
    ));
    assert_eq!(
        phases(&actions),
        [Phase::Ended(EndCause::Reason {
            reason: wire::EndReason::TakenOver,
            by_device: "iPad".into()
        })]
    );
    assert!(actions.contains(&SessionAction::Present(PresentCommand::Thumbnail)));
    assert!(actions.contains(&SessionAction::Close { link }));
}

#[test]
fn a_role_change_restarts_the_session_at_once() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let actions = harness.feed(control(
        link,
        Server::Ended(wire::Ended {
            reason: wire::EndReason::RoleChanged as i32,
            by_device: String::new(),
        }),
    ));
    assert_eq!(phases(&actions), [Phase::Starting]);
    let next = link_of(&actions);
    assert_ne!(next, link);
    assert_eq!(names(&sent(&harness.feed(connected(next)))), ["Hello", "Start"]);
}

#[test]
fn a_lost_stream_reconnects_with_backoff_and_the_resume_token() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let actions = harness.feed(SessionEvent::Disconnected { link });
    assert_eq!(phases(&actions), [Phase::Reconnecting]);
    let mut attempts = Vec::new();
    let mut last = harness.clock().now_us();
    for _ in 0..7 {
        let (at, link) = next_connect(&mut harness);
        attempts.push(at - last);
        harness.feed(SessionEvent::ConnectFailed {
            link,
            failure: ConnectFailure::TimedOut,
        });
        last = at;
    }
    assert_eq!(
        attempts,
        [
            250_000, 500_000, 1_000_000, 2_000_000, 4_000_000, 4_000_000, 4_000_000
        ]
    );
}

fn next_connect(harness: &mut Harness<Session>) -> (u64, LinkId) {
    while let Some(deadline) = harness.machine().next_deadline() {
        let fired = harness.advance_to(deadline);
        if let Some(found) = fired.iter().find_map(|(at, action)| match action {
            SessionAction::Connect { link, .. } => Some((*at, *link)),
            _ => None,
        }) {
            return found;
        }
    }
    panic!("no reconnect was scheduled")
}

fn reconnecting(harness: &mut Harness<Session>) -> LinkId {
    let link = streaming(harness);
    harness.feed(SessionEvent::Disconnected { link });
    let fired = plain(harness.advance(Duration::from_millis(250)));
    link_of(&fired)
}

#[test]
fn a_resumed_welcome_returns_to_streaming_and_keeps_counting_input() {
    let mut harness = harness(config(false));
    let first_input = {
        let link = streaming(&mut harness);
        harness.feed(SessionEvent::Surface(SurfaceChange::Attached {
            size: openremote_media::Size::new(1920, 1080),
            scale_milli: 1_000,
            refresh_millihz: 60_000,
        }));
        let actions = harness.feed(SessionEvent::Input(ShellInput::Key {
            code: 0x00,
            down: true,
            repeat: false,
        }));
        assert!(actions.iter().any(|action| matches!(
            action,
            SessionAction::SendInput { link: sent_on, event } if *sent_on == link && event.seq == 1
        )));
        harness.feed(SessionEvent::Disconnected { link });
        link
    };
    let link = link_of(&plain(harness.advance(Duration::from_millis(250))));
    assert_ne!(link, first_input);
    assert_eq!(
        hello(&harness.feed(connected(link))).resume_token,
        Bytes::from(vec![1; 32])
    );
    let resumed = wire::Welcome {
        resumed: true,
        ..welcome()
    };
    let actions = harness.feed(control(link, Server::Welcome(resumed)));
    assert_eq!(phases(&actions), [Phase::Streaming]);
    harness.feed(control(link, session_started(2)));
    let actions = harness.feed(SessionEvent::Input(ShellInput::Key {
        code: 0x00,
        down: false,
        repeat: false,
    }));
    assert!(actions.iter().any(|action| matches!(
        action,
        SessionAction::SendInput { event, .. } if event.seq == 2
    )));
}

#[test]
fn a_welcome_that_cannot_resume_starts_a_new_session_keeping_the_last_frame() {
    let mut harness = harness(config(false));
    let link = reconnecting(&mut harness);
    harness.feed(connected(link));
    let actions = harness.feed(control(link, Server::Welcome(welcome())));
    assert_eq!(phases(&actions), [Phase::Starting]);
    assert_eq!(names(&sent(&actions)), ["Start"]);
    assert!(!actions.contains(&SessionAction::Present(PresentCommand::Thumbnail)));
}

fn file_fetches(actions: &[SessionAction]) -> Vec<(Option<LinkId>, u64)> {
    actions
        .iter()
        .filter_map(|action| match action {
            SessionAction::Transfer {
                link,
                action: TransferAction::Fetch { offset, .. },
            } => Some((*link, *offset)),
            _ => None,
        })
        .collect()
}

fn cut_off_while_receiving_a_file(harness: &mut Harness<Session>) -> LinkId {
    let link = streaming(harness);
    let list = wire::FileList {
        transfer_id: 7,
        entries: vec![wire::FileEntry {
            path: "movie.mov".into(),
            size: 1_000,
            directory: false,
        }],
    };
    harness.feed(SessionEvent::Transfer(TransferEvent::FileListPulled {
        offer_id: 7,
        data: Some(Bytes::from(openremote_proto::Message::encode_to_vec(&list))),
    }));
    harness.feed(SessionEvent::Command(Command::ReceiveFiles("/in".into())));
    let started = harness.feed(SessionEvent::Transfer(TransferEvent::FolderListed {
        names: Vec::new(),
        free_bytes: None,
    }));
    assert_eq!(file_fetches(&started), [(Some(link), 0)]);
    harness.feed(SessionEvent::Disconnected { link });
    let parked = harness.feed(SessionEvent::Transfer(TransferEvent::Fetched {
        transfer_id: 7,
        index: 0,
        received: 400,
        complete: false,
    }));
    assert_eq!(file_fetches(&parked), []);
    let link = link_of(&plain(harness.advance(Duration::from_millis(250))));
    harness.feed(connected(link));
    link
}

#[test]
fn a_file_cut_off_by_a_lost_connection_continues_from_its_offset_once_the_session_resumes() {
    let mut harness = harness(config(false));
    let link = cut_off_while_receiving_a_file(&mut harness);
    let resumed = wire::Welcome {
        resumed: true,
        ..welcome()
    };
    harness.feed(control(link, Server::Welcome(resumed)));
    let actions = harness.feed(control(link, session_started(2)));
    assert_eq!(file_fetches(&actions), [(Some(link), 400)]);
}

#[test]
fn a_file_cut_off_by_a_lost_connection_is_forgotten_when_a_new_session_starts_instead() {
    let mut harness = harness(config(false));
    let link = cut_off_while_receiving_a_file(&mut harness);
    harness.feed(control(link, Server::Welcome(welcome())));
    let actions = harness.feed(control(link, session_started(2)));
    assert_eq!(file_fetches(&actions), []);
}

#[test]
fn reconnecting_gives_up_after_thirty_seconds() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let lost_at = harness.clock().now_us();
    harness.feed(SessionEvent::Disconnected { link });
    let (_, retry) = next_connect(&mut harness);
    harness.feed(SessionEvent::ConnectFailed {
        link: retry,
        failure: ConnectFailure::TimedOut,
    });
    let fired = harness.advance(Duration::from_secs(31));
    let ended_at = fired
        .iter()
        .find_map(|(at, action)| match action {
            SessionAction::Update(Update::Phase(Phase::Ended(_))) => Some(*at),
            _ => None,
        })
        .unwrap();
    assert_eq!(ended_at, lost_at + 30_000_000);
    assert_eq!(harness.machine().phase(), &ended(Problem::ConnectionLost));
}

#[test]
fn rate_limited_handshakes_retry_three_times_one_second_apart() {
    let mut harness = harness(config(false));
    let mut link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    let limited = || {
        Server::Reject(wire::Reject {
            reason: wire::RejectReason::RateLimited as i32,
        })
    };
    for _ in 0..3 {
        harness.feed(connected(link));
        assert_eq!(phases(&harness.feed(control(link, limited()))), []);
        let fired = harness.advance(Duration::from_secs(1));
        assert_eq!(fired.len(), 1);
        link = link_of(&plain(fired));
    }
    harness.feed(connected(link));
    assert_eq!(
        phases(&harness.feed(control(link, limited()))),
        [ended(Problem::Unexpected("rate-limited".into()))]
    );
}

#[test]
fn a_protocol_version_mismatch_asks_the_version_endpoint_who_is_older() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    let actions = harness.feed(SessionEvent::ConnectFailed {
        link,
        failure: ConnectFailure::AlpnMismatch,
    });
    assert_eq!(actions, [SessionAction::CheckVersion { pin: None }]);
    let info = wire::VersionInfo {
        app_version: "0.9.0".into(),
        majors: vec![0],
    };
    let actions = harness.feed(SessionEvent::VersionChecked(Some(info)));
    assert_eq!(phases(&actions), [ended(Problem::UpdateRequired(Side::Host))]);
}

#[test]
fn the_first_welcome_pins_the_host_key_and_later_connections_check_it() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(connected(link));
    let actions = harness.feed(control(link, Server::Welcome(welcome())));
    let remembered = actions.iter().find_map(|action| match action {
        SessionAction::Update(Update::Remember(record)) => Some(record.clone()),
        _ => None,
    });
    let remembered = remembered.unwrap();
    assert_eq!(remembered.pin, Some(Fingerprint([9; 32])));
    assert_eq!(remembered.name, "Mac mini");
    harness.feed(SessionEvent::Command(Command::Cancel));
    let actions = harness.feed(SessionEvent::Command(Command::Preconnect));
    assert!(matches!(
        actions[..],
        [
            _,
            SessionAction::Connect {
                pin: Some(Fingerprint([9, ..])),
                ..
            }
        ]
    ));
}

#[test]
fn on_ios_the_welcome_must_name_the_node_the_directory_gave() {
    let mut cfg = config(false);
    cfg.identity = IdentitySource::DirectoryOrQr;
    let mut harness = harness(cfg);
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    harness.feed(connected(link));
    let impostor = wire::Welcome {
        stable_node_id: "nSomeoneElse".into(),
        ..welcome()
    };
    let actions = harness.feed(control(link, Server::Welcome(impostor)));
    assert_eq!(phases(&actions), [ended(Problem::HostKeyChanged)]);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, SessionAction::Update(Update::Remember(_))))
    );
}

#[test]
fn display_and_window_changes_are_debounced_into_one_configure() {
    let mut harness = harness(config(false));
    streaming(&mut harness);
    harness.feed(SessionEvent::Command(Command::SwitchDisplay(3)));
    harness.advance(Duration::from_millis(100));
    harness.feed(SessionEvent::Surface(SurfaceChange::Attached {
        size: openremote_media::Size::new(2400, 1600),
        scale_milli: 2_000,
        refresh_millihz: 120_000,
    }));
    let early = sent(&plain(harness.advance(Duration::from_millis(299))));
    assert!(!names(&early).contains(&"Configure"));
    let configures: Vec<wire::Configure> = sent(&plain(harness.advance(Duration::from_millis(1))))
        .into_iter()
        .filter_map(|message| match message {
            Msg::Configure(configure) => Some(configure),
            _ => None,
        })
        .collect();
    assert_eq!(configures.len(), 1);
    assert_eq!(configures[0].display_id, 3);
    assert_eq!(
        configures[0].window_size,
        Some(wire::Size {
            width: 1200,
            height: 800
        })
    );
    assert_eq!(configures[0].window_scale_milli, 2_000);
}

#[test]
fn disconnecting_says_goodbye_and_closes_after_a_grace_period() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let actions = harness.feed(SessionEvent::Command(Command::Disconnect));
    assert_eq!(names(&sent(&actions)), ["Goodbye"]);
    assert_eq!(phases(&actions), [Phase::Ended(EndCause::quiet())]);
    assert!(!actions.contains(&SessionAction::Close { link }));
    let fired = harness.advance(Duration::from_secs(1));
    assert!(fired.contains(&(1_000_000, SessionAction::Close { link })));
}

#[test]
fn events_from_an_abandoned_connection_are_ignored() {
    let mut harness = harness(config(false));
    let old = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(SessionEvent::Command(Command::Cancel));
    let new = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    assert_eq!(harness.feed(connected(old)), [SessionAction::Close { link: old }]);
    assert_eq!(harness.feed(control(old, Server::Welcome(welcome()))), []);
    assert_eq!(harness.feed(SessionEvent::Disconnected { link: old }), []);
    assert_eq!(harness.machine().phase(), &Phase::Preconnecting);
    assert_ne!(old, new);
}

#[test]
fn view_only_sessions_send_no_input() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: true })));
    harness.feed(connected(link));
    harness.feed(control(link, Server::Welcome(welcome())));
    harness.feed(control(link, session_started(1)));
    let actions = harness.feed(SessionEvent::Input(ShellInput::Key {
        code: 0x00,
        down: true,
        repeat: false,
    }));
    assert_eq!(actions, []);
}

#[test]
fn the_escape_shortcut_reaches_the_app() {
    let mut harness = harness(config(false));
    streaming(&mut harness);
    let mut actions = Vec::new();
    for code in [0x3b, 0x3a, 0x37, 0x35] {
        actions.extend(harness.feed(SessionEvent::Input(ShellInput::Key {
            code,
            down: true,
            repeat: false,
        })));
    }
    assert_eq!(actions.last(), Some(&SessionAction::Update(Update::Escape)));
}

#[test]
fn host_cursor_moves_arrive_in_surface_pixels() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    harness.feed(SessionEvent::Surface(SurfaceChange::Attached {
        size: openremote_media::Size::new(960, 540),
        scale_milli: 1_000,
        refresh_millihz: 60_000,
    }));
    let datagram = HostDatagram {
        tseq: 0,
        payload: HostPayload::Cursor(CursorPosition {
            display: 2,
            x: 65_535,
            y: 0,
            applied_input_seq: 0,
        }),
    };
    let actions = harness.feed(SessionEvent::Datagram { link, datagram });
    assert!(
        actions.contains(&SessionAction::Update(Update::Cursor(CursorUpdate::Moved(
            crate::input::SurfacePoint { x: 960.0, y: 0.0 }
        ))))
    );
}

#[test]
fn a_new_surface_reconfigures_the_presenter_and_asks_for_a_keyframe() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    harness.feed(SessionEvent::Datagram {
        link,
        datagram: keyframe(1),
    });
    let actions = harness.feed(SessionEvent::Surface(SurfaceChange::Attached {
        size: openremote_media::Size::new(1920, 1080),
        scale_milli: 1_000,
        refresh_millihz: 60_000,
    }));
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, SessionAction::Present(PresentCommand::Configure(_))))
    );
    assert!(names(&sent(&actions)).contains(&"KeyframeRequest"));
}

#[test]
fn a_surface_attached_before_the_first_keyframe_waits_for_it_without_asking() {
    let mut harness = harness(config(false));
    streaming(&mut harness);
    let actions = harness.feed(SessionEvent::Surface(SurfaceChange::Attached {
        size: openremote_media::Size::new(1920, 1080),
        scale_milli: 1_000,
        refresh_millihz: 60_000,
    }));
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, SessionAction::Present(PresentCommand::Configure(_))))
    );
    assert_eq!(names(&sent(&actions)), Vec::<&str>::new());
}

#[test]
fn host_conditions_during_a_session_become_a_notice() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let changed = wire::host_event::Event::ConditionsChanged(wire::ConditionsChanged {
        conditions: vec![wire::HostCondition::LockedUnviewable as i32],
    });
    let actions = harness.feed(SessionEvent::HostEvent { link, event: changed });
    assert!(actions.contains(&SessionAction::Update(Update::Notice(Some(
        Problem::LockedUnviewable
    )))));
}

fn remembered(actions: &[SessionAction]) -> Vec<HostRecord> {
    actions
        .iter()
        .filter_map(|action| match action {
            SessionAction::Update(Update::Remember(record)) => Some(record.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_settled_bitrate_from_the_host_is_remembered_once_per_change() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let settled = |bps| wire::host_event::Event::BitrateSettled(wire::BitrateSettled { bps });
    let actions = harness.feed(SessionEvent::HostEvent {
        link,
        event: settled(7_000_000),
    });
    let records = remembered(&actions);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].last_bitrate_bps, 7_000_000);
    for repeated in [7_000_000, 0] {
        let actions = harness.feed(SessionEvent::HostEvent {
            link,
            event: settled(repeated),
        });
        assert_eq!(remembered(&actions), []);
    }
}

#[test]
fn the_start_carries_the_bitrate_remembered_for_this_host() {
    for remembered in [0, 3_500_000] {
        let mut cfg = config(false);
        cfg.record.last_bitrate_bps = remembered;
        let mut harness = harness(cfg);
        let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
        let actions = harness.feed(connected(link));
        assert_eq!(start_message(&actions).start_bitrate_bps, remembered);
    }
}

#[test]
fn a_presenter_that_cannot_be_configured_ends_the_session_with_a_problem_and_says_goodbye() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let actions = harness.feed(SessionEvent::PresentFailed(
        openremote_media::CallError::Unsupported,
    ));
    assert_eq!(names(&sent(&actions)), ["Goodbye"]);
    assert_eq!(phases(&actions), [ended(Problem::NoUsableCodec)]);
    let fired = harness.advance(Duration::from_secs(1));
    assert!(fired.contains(&(1_000_000, SessionAction::Close { link })));
}

fn keyframe(epoch: u16) -> HostDatagram {
    HostDatagram {
        tseq: 0,
        payload: HostPayload::Video(VideoFragment {
            header: FragmentHeader {
                flags: FrameFlags::KEYFRAME,
                epoch,
                frame: 0,
                frag: 0,
                count: 1,
            },
            timing: None,
            payload: Bytes::from_static(b"keyframe"),
        }),
    }
}

#[test]
fn a_presenter_that_wants_a_keyframe_sends_one_request_to_the_host() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    harness.feed(SessionEvent::Datagram {
        link,
        datagram: keyframe(1),
    });
    let actions = harness.feed(SessionEvent::KeyframeWanted);
    assert_eq!(names(&sent(&actions)), ["KeyframeRequest"]);
    let again = harness.feed(SessionEvent::KeyframeWanted);
    assert_eq!(names(&sent(&again)), Vec::<&str>::new());
}

#[test]
fn a_keyframe_wanted_outside_a_stream_changes_nothing() {
    let mut harness = harness(config(false));
    assert_eq!(harness.feed(SessionEvent::KeyframeWanted), []);
}

#[test]
fn a_presenter_failing_while_streaming_ends_the_session_as_unexpected() {
    let mut harness = harness(config(false));
    streaming(&mut harness);
    let actions = harness.feed(SessionEvent::PresentFailed(openremote_media::CallError::Failed(
        "device removed".to_owned(),
    )));
    assert_eq!(
        phases(&actions),
        [ended(Problem::Unexpected("present-failed".to_owned()))]
    );
}

#[test]
fn a_present_failure_after_the_session_ended_changes_nothing() {
    let mut harness = harness(config(false));
    streaming(&mut harness);
    harness.feed(SessionEvent::Command(Command::Disconnect));
    let actions = harness.feed(SessionEvent::PresentFailed(openremote_media::CallError::TimedOut));
    assert_eq!(actions, []);
    assert_eq!(harness.machine().phase(), &Phase::Ended(EndCause::quiet()));
}

#[test]
fn a_streaming_session_reports_to_the_host_every_second() {
    let mut harness = harness(config(false));
    streaming(&mut harness);
    let fired = plain(harness.advance(Duration::from_secs(1)));
    assert!(names(&sent(&fired)).contains(&"ViewerReport"));
    assert!(
        fired
            .iter()
            .any(|action| matches!(action, SessionAction::Update(Update::Stats(_))))
    );
}

#[test]
fn clipboard_watching_follows_the_control_role() {
    let mut harness = harness(config(false));
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Start { view_only: false })));
    harness.feed(connected(link));
    harness.feed(control(link, Server::Welcome(welcome())));
    let actions = harness.feed(control(link, session_started(1)));
    assert!(actions.contains(&SessionAction::Transfer {
        link: Some(link),
        action: TransferAction::Watch(true)
    }));
    let actions = harness.feed(SessionEvent::Disconnected { link });
    assert!(actions.contains(&SessionAction::Transfer {
        link: None,
        action: TransferAction::Watch(false)
    }));
}

fn listing() -> wire::Directory {
    wire::Directory {
        entries: vec![wire::DirectoryEntry {
            stable_node_id: "nGamingPC".into(),
            name: "Gaming PC".into(),
            ..wire::DirectoryEntry::default()
        }],
    }
}

fn ready(harness: &mut Harness<Session>) -> LinkId {
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(connected(link));
    harness.feed(control(link, Server::Welcome(welcome())));
    link
}

#[test]
fn a_welcomed_session_carries_one_directory_request_and_forwards_its_answer() {
    let mut harness = harness(config(false));
    let link = streaming(&mut harness);
    let actions = harness.feed(SessionEvent::Command(Command::RequestDirectory));
    assert_eq!(names(&sent(&actions)), ["DirectoryRequest"]);
    assert_eq!(harness.feed(SessionEvent::Command(Command::RequestDirectory)), []);
    assert_eq!(
        harness.feed(control(link, Server::Directory(listing()))),
        [SessionAction::Update(Update::Directory(Some(listing())))]
    );
    assert_eq!(harness.feed(control(link, Server::Directory(listing()))), []);
}

#[test]
fn an_unanswered_directory_request_comes_back_empty_after_800_ms() {
    let mut harness = harness(config(false));
    let link = ready(&mut harness);
    let actions = harness.feed(SessionEvent::Command(Command::RequestDirectory));
    assert_eq!(names(&sent(&actions)), ["DirectoryRequest"]);
    assert_eq!(harness.advance(Duration::from_millis(799)), []);
    assert_eq!(
        harness.advance(Duration::from_millis(1)),
        [(800_000, SessionAction::Update(Update::Directory(None)))]
    );
    assert_eq!(harness.feed(control(link, Server::Directory(listing()))), []);
}

#[test]
fn a_directory_request_without_a_welcomed_connection_comes_back_empty_at_once() {
    let mut harness = harness(config(false));
    assert_eq!(
        harness.feed(SessionEvent::Command(Command::RequestDirectory)),
        [SessionAction::Update(Update::Directory(None))]
    );
    let link = link_of(&harness.feed(SessionEvent::Command(Command::Preconnect)));
    harness.feed(connected(link));
    assert_eq!(
        harness.feed(SessionEvent::Command(Command::RequestDirectory)),
        [SessionAction::Update(Update::Directory(None))]
    );
}
