use openremote_auth::{ApprovedDevice, Fingerprint};
use openremote_media::{CallError, HostCondition, Role as MediaRole};
use openremote_proto::wire::{
    ApprovalOutcome, EndReason, Goodbye, PermissionKind, Purpose, Role, StartRefusedReason, client_message,
    server_message,
};

use super::*;
use crate::control::{Reply, Request};
use crate::machine::{Attachment, ClipboardOp, DisplayOp, Save, SystemOp};
use crate::media::MediaSignal;
use crate::testing::SoftwareKey;

const END_PROCESSING_WITH_LOCK: [HostCommand; 7] = [
    HostCommand::Detach,
    HostCommand::Stream(StreamOp::Stop),
    HostCommand::Audio(false),
    HostCommand::Clipboard(ClipboardOp::Unwatch),
    HostCommand::System(SystemOp::HoldAwake(false)),
    HostCommand::System(SystemOp::LockScreen),
    HostCommand::System(SystemOp::Indicator(None)),
];

fn position(out: &[HostCommand], wanted: &HostCommand) -> usize {
    out.iter()
        .position(|command| command == wanted)
        .unwrap_or_else(|| panic!("{wanted:?} missing from {out:?}"))
}

fn tail(out: &[HostCommand]) -> Vec<HostCommand> {
    out.iter()
        .filter(|command| {
            matches!(
                command,
                HostCommand::Detach
                    | HostCommand::Stream(StreamOp::Stop)
                    | HostCommand::Audio(_)
                    | HostCommand::Clipboard(_)
                    | HostCommand::Display(_)
                    | HostCommand::System(_)
            )
        })
        .cloned()
        .collect()
}

fn attachment(out: &[HostCommand]) -> Attachment {
    out.iter()
        .find_map(|command| match command {
            HostCommand::Attach(attachment) => Some(*attachment),
            _ => None,
        })
        .expect("an attachment")
}

fn refusal(out: &[HostCommand], conn: u64) -> StartRefusedReason {
    refused(out, conn)
        .and_then(|refused| StartRefusedReason::try_from(refused.reason).ok())
        .expect("a refusal")
}

fn end_reason(out: &[HostCommand], conn: u64) -> Option<EndReason> {
    ended(out, conn).and_then(|ended| EndReason::try_from(ended.reason).ok())
}

fn epoch(out: &[HostCommand]) -> u16 {
    request(out).expect("a stream start").epoch
}

fn control(host: &mut Host, request: Request) -> Vec<HostCommand> {
    host.feed(HostSignal::Control {
        ticket: 7,
        request,
        unix_s: 1_700_000_000,
    })
}

#[test]
fn a_session_starts_from_the_bitrate_the_viewer_remembers_within_the_controller_limits() {
    let cases = [
        (0, false, 10_000_000),
        (0, true, 5_000_000),
        (3_000_000, false, 3_000_000),
        (60_000_000, false, 60_000_000),
        (60_000_000, true, 5_000_000),
        (1_000, false, 500_000),
        (u32::MAX, false, 200_000_000),
    ];
    for (remembered, data_saver, expected) in cases {
        let mut host = Host::new();
        host.connect(1, Some(alice()));
        host.hello(1, hello(Purpose::Session));
        let out = host.start(
            1,
            Start {
                configure: Some(Configure {
                    data_saver,
                    ..Configure::default()
                }),
                start_bitrate_bps: remembered,
                ..Start::default()
            },
        );
        assert_eq!(attachment(&out).start_bps, expected, "{remembered} {data_saver}");
        assert_eq!(request(&out).map(|request| request.bitrate), Some(expected));
    }
}

#[test]
fn a_start_attaches_media_before_the_stream_and_announces_the_session_after_it() {
    let mut host = Host::new();
    host.connect(1, Some(alice()));
    host.hello(1, hello(Purpose::Session));
    let out = host.start(1, Start::default());
    let attach = out
        .iter()
        .position(|command| matches!(command, HostCommand::Attach(_)))
        .unwrap();
    let media = out
        .iter()
        .position(|command| matches!(command, HostCommand::Media(MediaSignal::Epoch(_))))
        .unwrap();
    let start = out
        .iter()
        .position(|command| matches!(command, HostCommand::Stream(StreamOp::Start(_))))
        .unwrap();
    assert!(attach < media && media < start);
    assert_eq!(sent(&out, 1), []);
    let attached = attachment(&out);
    assert_eq!(
        (attached.role, attached.input_seq, attached.fec, attached.audio),
        (MediaRole::Control, 0, true, true)
    );
    let started = host.started(&out);
    assert!(matches!(
        sent(&started, 1).as_slice(),
        [
            server_message::Msg::SessionStarted(_),
            server_message::Msg::StreamStarted(_)
        ]
    ));
    let session = session_started(&started, 1);
    assert_eq!((session.session_id.len(), session.resume_token.len()), (16, 32));
    assert_eq!(session.role, i32::from(Role::Control));
    for command in [
        HostCommand::System(SystemOp::HoldAwake(true)),
        HostCommand::Audio(true),
        HostCommand::Clipboard(ClipboardOp::Watch),
    ] {
        position(&started, &command);
    }
    assert!(
        started
            .iter()
            .any(|command| matches!(command, HostCommand::System(SystemOp::Indicator(Some(_)))))
    );
}

#[test]
fn start_refusals_follow_the_spec_order() {
    let blocked = |state: SystemState| {
        let mut host = Host::new();
        host.feed(HostSignal::System(state));
        host
    };
    let cases = [
        (
            blocked(SystemState {
                missing_permissions: vec![openremote_media::PermissionKind::Screen],
                ..SystemState::default()
            }),
            StartRefusedReason::PermissionMissing,
        ),
        (
            blocked(condition(HostCondition::LockedUnviewable)),
            StartRefusedReason::LockedUnviewable,
        ),
        (
            blocked(condition(HostCondition::ConsentRequired)),
            StartRefusedReason::ConsentRequired,
        ),
    ];
    for (mut host, expected) in cases {
        host.connect(1, Some(alice()));
        host.hello(1, hello(Purpose::Session));
        let out = host.start(1, Start::default());
        assert_eq!(refusal(&out, 1), expected);
        assert!(request(&out).is_none());
    }
    let mut host = Host::new();
    host.connect(1, Some(alice()));
    host.hello(
        1,
        Hello {
            decode_caps: None,
            ..hello(Purpose::Session)
        },
    );
    assert_eq!(
        refusal(&host.start(1, Start::default()), 1),
        StartRefusedReason::NoUsableCodec
    );
}

#[test]
fn a_missing_screen_permission_names_the_permission() {
    let mut host = Host::new();
    host.feed(HostSignal::System(SystemState {
        missing_permissions: vec![openremote_media::PermissionKind::Screen],
        ..SystemState::default()
    }));
    host.connect(1, Some(alice()));
    host.hello(1, hello(Purpose::Session));
    let refused = refused(&host.start(1, Start::default()), 1).unwrap();
    assert_eq!(refused.permission, i32::from(PermissionKind::Screen));
}

#[test]
fn a_missing_input_permission_starts_a_view_session() {
    let mut host = Host::new();
    host.feed(HostSignal::System(missing_input()));
    host.connect(1, Some(alice()));
    host.hello(1, hello(Purpose::Session));
    let out = host.start(1, Start::default());
    assert_eq!(attachment(&out).role, MediaRole::View);
    let started = host.started(&out);
    assert_eq!(session_started(&started, 1).role, i32::from(Role::View));
    assert!(!started.contains(&HostCommand::Clipboard(ClipboardOp::Watch)));
}

#[test]
fn a_capture_that_fails_to_start_refuses_with_capture_failed() {
    let mut host = Host::new();
    host.connect(1, Some(alice()));
    host.hello(1, hello(Purpose::Session));
    let out = host.start(1, Start::default());
    let out = host.feed(HostSignal::StreamStarted {
        epoch: epoch(&out),
        result: Err(CallError::Failed("no frames".to_owned())),
    });
    assert_eq!(refusal(&out, 1), StartRefusedReason::CaptureFailed);
    position(&out, &HostCommand::Detach);
    assert!(host.harness.machine().session.is_none());
}

#[test]
fn a_second_start_while_one_is_in_flight_is_busy_without_take_over() {
    let mut host = Host::new();
    for conn in [1, 2] {
        host.connect(conn, Some(alice()));
        host.hello(conn, hello(Purpose::Session));
    }
    host.start(1, Start::default());
    let out = host.start(
        2,
        Start {
            take_over: true,
            ..Start::default()
        },
    );
    assert_eq!(refusal(&out, 2), StartRefusedReason::Busy);
}

#[test]
fn busy_tells_whether_the_requester_may_take_over() {
    let cases = [
        (alice(), false, true),
        (bob(), false, false),
        (bob(), true, false),
    ];
    for (peer, take_over, can_take_over) in cases {
        let mut host = Host::new();
        host.session(1);
        host.connect(2, Some(peer));
        host.hello(2, hello(Purpose::Session));
        let out = host.start(
            2,
            Start {
                take_over,
                ..Start::default()
            },
        );
        let refused = refused(&out, 2).unwrap();
        assert_eq!(refused.reason, i32::from(StartRefusedReason::Busy));
        let busy = refused.busy.unwrap();
        assert_eq!(busy.can_take_over, can_take_over);
        assert_eq!(busy.user_name, "Alice");
    }
}

#[test]
fn a_take_over_ends_the_old_session_without_end_processing() {
    let mut host = Host::new();
    let first = session_started(&host.session(1), 1);
    host.connect(2, Some(alice()));
    host.hello(
        2,
        Hello {
            device_name: "MacBook".to_owned(),
            ..hello(Purpose::Session)
        },
    );
    let out = host.start(
        2,
        Start {
            take_over: true,
            ..Start::default()
        },
    );
    let ended = ended(&out, 1).unwrap();
    assert_eq!(ended.reason, i32::from(EndReason::TakenOver));
    assert_eq!(ended.by_device, "MacBook");
    assert!(closes(&out, 1));
    for absent in [
        HostCommand::System(SystemOp::LockScreen),
        HostCommand::System(SystemOp::HoldAwake(false)),
        HostCommand::Display(DisplayOp::RestoreJournal),
    ] {
        assert!(!out.contains(&absent));
    }
    assert_eq!(attachment(&out).input_seq, 0);
    let started = host.started(&out);
    let second = session_started(&started, 2);
    assert_ne!(first.session_id, second.session_id);
    assert!(!started.contains(&HostCommand::System(SystemOp::HoldAwake(true))));
}

#[test]
fn a_take_over_whose_stream_fails_runs_end_processing_for_the_old_session() {
    let mut host = Host::new();
    host.session(1);
    host.connect(2, Some(alice()));
    host.hello(2, hello(Purpose::Session));
    let out = host.start(
        2,
        Start {
            take_over: true,
            ..Start::default()
        },
    );
    let out = host.feed(HostSignal::StreamStarted {
        epoch: epoch(&out),
        result: Err(CallError::Unsupported),
    });
    assert_eq!(refusal(&out, 2), StartRefusedReason::CaptureFailed);
    position(&out, &HostCommand::System(SystemOp::LockScreen));
}

#[test]
fn goodbye_ends_with_viewer_left_and_runs_end_processing_in_order() {
    let mut host = Host::new();
    host.session(1);
    let out = host.client(1, client_message::Msg::Goodbye(Goodbye {}));
    assert_eq!(end_reason(&out, 1), Some(EndReason::ViewerLeft));
    assert!(closes(&out, 1));
    assert_eq!(tail(&out), END_PROCESSING_WITH_LOCK);
}

#[test]
fn the_lock_setting_decides_whether_the_screen_locks_at_the_end() {
    let mut setup = setup();
    setup.config.lock_on_end = false;
    let mut host = Host::with(setup);
    host.session(1);
    let out = host.client(1, client_message::Msg::Goodbye(Goodbye {}));
    assert!(!out.contains(&HostCommand::System(SystemOp::LockScreen)));
}

#[test]
fn the_host_side_end_request_ends_with_host_ended() {
    let mut host = Host::new();
    host.session(1);
    let out = host.feed(HostSignal::EndRequested);
    assert_eq!(end_reason(&out, 1), Some(EndReason::HostEnded));
    let mut host = Host::new();
    host.session(1);
    let out = control(&mut host, Request::EndSession);
    assert_eq!(end_reason(&out, 1), Some(EndReason::HostEnded));
    assert!(out.contains(&HostCommand::Reply {
        ticket: 7,
        reply: Reply::Done
    }));
}

#[test]
fn disabling_the_host_ends_the_session_and_closes_every_connection() {
    let mut host = Host::new();
    host.session(1);
    host.connect(2, Some(alice()));
    host.hello(2, hello(Purpose::Watch));
    let out = control(&mut host, Request::SetEnabled(false));
    assert_eq!(end_reason(&out, 1), Some(EndReason::HostDisabled));
    assert!(closes(&out, 1) && closes(&out, 2));
    assert!(
        out.iter()
            .any(|command| matches!(command, HostCommand::Save(Save::Config(config)) if !config.enabled))
    );
}

#[test]
fn shutting_down_tells_the_viewer_and_exits() {
    let mut host = Host::new();
    host.session(1);
    let out = host.feed(HostSignal::Shutdown);
    assert_eq!(end_reason(&out, 1), Some(EndReason::HostShuttingDown));
    assert_eq!(out.last(), Some(&HostCommand::Exit));
}

#[test]
fn a_lost_connection_suspends_and_a_resume_within_30_s_continues_the_session() {
    let mut host = Host::new();
    let out = host.session(1);
    let first = session_started(&out, 1);
    let first_epoch = epoch(&out);
    host.feed(HostSignal::InputApplied(41));
    let out = host.feed(HostSignal::Closed(ConnId(1)));
    assert_eq!(
        tail(&out),
        [
            HostCommand::Detach,
            HostCommand::Stream(StreamOp::Stop),
            HostCommand::Audio(false)
        ]
    );
    assert!(ended(&out, 1).is_none());
    host.advance_us(29_000_000);
    host.connect_as(2, device(1), Some(alice()));
    let out = host.hello(
        2,
        Hello {
            resume_token: first.resume_token.clone(),
            ..hello(Purpose::Session)
        },
    );
    assert!(matches!(
        sent(&out, 2).as_slice(),
        [server_message::Msg::Welcome(welcome), server_message::Msg::SessionStarted(_)] if welcome.resumed
    ));
    let resumed = session_started(&out, 2);
    assert_eq!(resumed.session_id, first.session_id);
    assert_ne!(resumed.resume_token, first.resume_token);
    assert_eq!(attachment(&out).input_seq, 41);
    assert!(epoch(&out) > first_epoch);
    let started = host.started(&out);
    assert!(matches!(
        sent(&started, 2).as_slice(),
        [server_message::Msg::StreamStarted(_)]
    ));
}

#[test]
fn a_resume_needs_the_same_device_certificate_and_a_fresh_session() {
    let mut host = Host::new();
    let token = session_started(&host.session(1), 1).resume_token;
    host.feed(HostSignal::Closed(ConnId(1)));
    host.connect_as(2, device(9), Some(alice()));
    let out = host.hello(
        2,
        Hello {
            resume_token: token.clone(),
            ..hello(Purpose::Session)
        },
    );
    assert!(!welcome(&out, 2).resumed);
    let out = host.advance_us(30_000_000);
    assert_eq!(
        tail(&out),
        [
            HostCommand::Stream(StreamOp::Stop),
            HostCommand::Audio(false),
            HostCommand::Clipboard(ClipboardOp::Unwatch),
            HostCommand::System(SystemOp::HoldAwake(false)),
            HostCommand::System(SystemOp::LockScreen),
            HostCommand::System(SystemOp::Indicator(None)),
        ]
    );
    host.connect_as(3, device(1), Some(alice()));
    let out = host.hello(
        3,
        Hello {
            resume_token: token,
            ..hello(Purpose::Session)
        },
    );
    assert!(!welcome(&out, 3).resumed);
}

#[test]
fn a_resume_while_the_old_connection_lingers_replaces_it() {
    let mut host = Host::new();
    let token = session_started(&host.session(1), 1).resume_token;
    host.connect_as(2, device(1), Some(alice()));
    let out = host.hello(
        2,
        Hello {
            resume_token: token,
            ..hello(Purpose::Session)
        },
    );
    assert!(closes(&out, 1));
    assert!(ended(&out, 1).is_none());
    assert!(welcome(&out, 2).resumed);
    assert_eq!(attachment(&out).conn, ConnId(2));
}

#[test]
fn whois_is_rechecked_every_60_s_and_on_netmap_changes() {
    let mut host = Host::new();
    host.session(1);
    let asked = |out: &[HostCommand]| {
        out.iter()
            .any(|command| matches!(command, HostCommand::WhoIs { conn, .. } if *conn == ConnId(1)))
    };
    assert!(!asked(&host.advance_us(59_999_999)));
    assert!(asked(&host.advance_us(1)));
    assert!(asked(&host.feed(HostSignal::NetmapChanged)));
}

#[test]
fn a_recheck_that_denies_ends_with_access_revoked_and_locks() {
    let mut host = Host::new();
    host.session(1);
    let out = host.feed(HostSignal::WhoIs {
        conn: ConnId(1),
        peer: Some(stranger()),
    });
    assert_eq!(end_reason(&out, 1), Some(EndReason::AccessRevoked));
    position(&out, &HostCommand::System(SystemOp::LockScreen));
    let mut host = Host::new();
    host.session(1);
    let out = host.feed(HostSignal::WhoIs {
        conn: ConnId(1),
        peer: None,
    });
    assert_eq!(end_reason(&out, 1), Some(EndReason::AccessRevoked));
}

#[test]
fn a_recheck_with_another_role_ends_with_role_changed_without_locking() {
    let mut host = Host::new();
    host.session_with(1, bob(), Configure::default());
    let out = host.feed(HostSignal::WhoIs {
        conn: ConnId(1),
        peer: Some(Peer {
            grants: vec![json!({"role": "view"})],
            ..bob()
        }),
    });
    assert_eq!(end_reason(&out, 1), Some(EndReason::RoleChanged));
    assert!(!out.contains(&HostCommand::System(SystemOp::LockScreen)));
    let mut host = Host::new();
    host.session_with(1, bob(), Configure::default());
    let out = host.feed(HostSignal::WhoIs {
        conn: ConnId(1),
        peer: Some(bob()),
    });
    assert!(ended(&out, 1).is_none());
}

#[test]
fn a_backend_failure_retries_once_after_500_ms_then_ends_with_capture_lost() {
    let mut host = Host::new();
    let out = host.session(1);
    let first = epoch(&out);
    let out = host.feed(HostSignal::StreamFailed { epoch: first });
    assert_eq!(tail(&out), [HostCommand::Stream(StreamOp::Stop)]);
    assert!(request(&host.advance_us(499_999)).is_none());
    let out = host.advance_us(1);
    let second = epoch(&out);
    assert!(second > first);
    host.started(&out);
    let out = host.feed(HostSignal::StreamFailed { epoch: second });
    assert_eq!(end_reason(&out, 1), Some(EndReason::CaptureLost));
}

#[test]
fn a_shown_frame_restores_the_retry_budget() {
    let mut host = Host::new();
    let out = host.session(1);
    host.feed(HostSignal::StreamFailed { epoch: epoch(&out) });
    let out = host.advance_us(500_000);
    let second = epoch(&out);
    host.started(&out);
    host.feed(HostSignal::FirstFrameSent(second));
    let out = host.feed(HostSignal::StreamFailed { epoch: second });
    assert!(ended(&out, 1).is_none());
    assert!(request(&host.advance_us(500_000)).is_some());
}

#[test]
fn failures_of_an_old_epoch_are_ignored() {
    let mut host = Host::new();
    let out = host.session(1);
    let out = host.feed(HostSignal::StreamFailed {
        epoch: epoch(&out).wrapping_sub(1),
    });
    assert_eq!(out, []);
}

#[test]
fn biometric_start_checks_and_the_approval_flow() {
    let key = SoftwareKey::generate();
    let mut setup = setup();
    setup.config.require_biometric = true;
    let mut host = Host::with(setup);
    host.connect(1, Some(alice()));
    let out = host.hello(
        1,
        Hello {
            biometric_public_key: key.public_key.clone().into(),
            ..hello(Purpose::Session)
        },
    );
    let greeting = welcome(&out, 1);
    assert!(greeting.biometric_required && !greeting.biometric_approved);
    let signed = |exporter: u8| Start {
        biometric_signature: key.sign(&[exporter; 32]).into(),
        ..Start::default()
    };
    let out = host.start(1, Start::default());
    assert_eq!(refusal(&out, 1), StartRefusedReason::BiometricNotApproved);
    let status = out
        .iter()
        .find_map(|command| match command {
            HostCommand::Status(status) => Some(status.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(status.approval_requests.len(), 1);
    assert_eq!(status.approval_requests[0].device_name, "iPad");
    let fingerprint = Fingerprint::of(&key.public_key);
    let out = control(
        &mut host,
        Request::DecideApproval {
            key: fingerprint.0,
            approve: true,
        },
    );
    assert!(
        sent(&out, 1).contains(&server_message::Msg::ApprovalDecided(wire::ApprovalDecided {
            outcome: ApprovalOutcome::Approved.into()
        }))
    );
    assert!(
        out.iter()
            .any(|command| matches!(command, HostCommand::Save(Save::Approved(_))))
    );
    assert_eq!(
        refusal(&host.start(1, Start::default()), 1),
        StartRefusedReason::BiometricRequired
    );
    assert_eq!(
        refusal(&host.start(1, signed(9)), 1),
        StartRefusedReason::BiometricInvalid
    );
    assert!(request(&host.start(1, signed(1))).is_some());
}

fn approved_host(key: &SoftwareKey, require_biometric: bool) -> Host {
    let mut setup = setup();
    setup.config.require_biometric = require_biometric;
    setup.approved.add(ApprovedDevice {
        public_key: key.public_key.clone(),
        device_name: "iPad".to_owned(),
        user_name: "Alice".to_owned(),
        approved_unix_s: 1,
    });
    Host::with(setup)
}

fn signed_start(host: &mut Host, conn: u8, key: &SoftwareKey) -> Vec<HostCommand> {
    host.connect(conn.into(), Some(alice()));
    host.hello(
        conn.into(),
        Hello {
            biometric_public_key: key.public_key.clone().into(),
            ..hello(Purpose::Session)
        },
    );
    host.start(
        conn.into(),
        Start {
            biometric_signature: key.sign(&[conn; 32]).into(),
            ..Start::default()
        },
    )
}

fn remove_approval(host: &mut Host, key: &SoftwareKey) -> Vec<HostCommand> {
    control(
        host,
        Request::RemoveApprovedDevice {
            key: Fingerprint::of(&key.public_key).0,
        },
    )
}

fn revoked(out: &[HostCommand], conn: u64) -> bool {
    ended(out, conn).is_some_and(|ended| ended.reason == i32::from(EndReason::AccessRevoked))
        && closes(out, conn)
}

#[test]
fn removing_an_approved_device_ends_its_session_and_its_resume_token_stops_working() {
    let key = SoftwareKey::generate();
    let mut host = approved_host(&key, true);
    let out = signed_start(&mut host, 1, &key);
    let token = session_started(&host.started(&out), 1).resume_token;
    assert!(revoked(&remove_approval(&mut host, &key), 1));
    host.connect_as(2, device(1), Some(alice()));
    let out = host.hello(
        2,
        Hello {
            resume_token: token,
            biometric_public_key: key.public_key.clone().into(),
            ..hello(Purpose::Session)
        },
    );
    assert!(!welcome(&out, 2).resumed);
}

#[test]
fn removing_an_approved_device_voids_a_session_that_lost_its_link() {
    let key = SoftwareKey::generate();
    let mut host = approved_host(&key, true);
    let out = signed_start(&mut host, 1, &key);
    host.started(&out);
    host.feed(HostSignal::Closed(ConnId(1)));
    let out = remove_approval(&mut host, &key);
    assert!(out.contains(&HostCommand::System(SystemOp::LockScreen)));
}

#[test]
fn removing_an_approved_device_stops_a_session_that_is_still_starting() {
    let key = SoftwareKey::generate();
    let mut host = approved_host(&key, true);
    let starting = signed_start(&mut host, 1, &key);
    assert!(revoked(&remove_approval(&mut host, &key), 1));
    let out = host.started(&starting);
    assert!(out.contains(&HostCommand::Stream(StreamOp::Stop)));
    assert_eq!(sent(&out, 1), []);
}

#[test]
fn removing_an_approved_device_leaves_other_sessions_alone() {
    let key = SoftwareKey::generate();
    let mut unprotected = approved_host(&key, false);
    let out = signed_start(&mut unprotected, 1, &key);
    unprotected.started(&out);
    assert_eq!(ended(&remove_approval(&mut unprotected, &key), 1), None);

    let other = SoftwareKey::generate();
    let mut shared = approved_host(&key, true);
    let out = signed_start(&mut shared, 1, &key);
    shared.started(&out);
    assert_eq!(ended(&remove_approval(&mut shared, &other), 1), None);
}

#[test]
fn an_unanswered_approval_expires_after_five_minutes() {
    let key = SoftwareKey::generate();
    let mut setup = setup();
    setup.config.require_biometric = true;
    let mut host = Host::with(setup);
    host.connect(1, Some(alice()));
    host.hello(
        1,
        Hello {
            biometric_public_key: key.public_key.clone().into(),
            ..hello(Purpose::Session)
        },
    );
    host.start(1, Start::default());
    let out = host.advance_us(300_000_000);
    assert!(
        sent(&out, 1).contains(&server_message::Msg::ApprovalDecided(wire::ApprovalDecided {
            outcome: ApprovalOutcome::Expired.into()
        }))
    );
    let out = control(
        &mut host,
        Request::DecideApproval {
            key: Fingerprint::of(&key.public_key).0,
            approve: false,
        },
    );
    assert!(out.iter().any(|command| matches!(
        command,
        HostCommand::Reply {
            reply: Reply::Failed { .. },
            ..
        }
    )));
}

#[test]
fn a_lower_quality_rung_restarts_the_stream_at_the_scaled_size_with_a_new_epoch() {
    let mut host = Host::new();
    let first = request(&host.session(1)).unwrap();
    let out = host.feed(HostSignal::Rescale(openremote_transport::Scale::Half));
    let scaled = request(&out).unwrap();
    assert!(scaled.epoch > first.epoch);
    assert_eq!(
        (scaled.pixel_size.w, scaled.pixel_size.h),
        (first.pixel_size.w / 2, first.pixel_size.h / 2)
    );
    host.started(&out);
    assert_eq!(
        host.feed(HostSignal::Rescale(openremote_transport::Scale::Half)),
        []
    );
}
