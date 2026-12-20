use openremote_media::HostCondition;
use openremote_proto::wire::{
    DirectoryEntry, DirectoryRequest, DisplayKind, Feature, Os, Purpose, RejectReason, Role, Start,
    client_message, server_message,
};

use super::*;

fn reject_reason(out: &[HostCommand], conn: u64) -> Option<RejectReason> {
    sent(out, conn).into_iter().find_map(|msg| match msg {
        server_message::Msg::Reject(reject) => RejectReason::try_from(reject.reason).ok(),
        _ => None,
    })
}

#[test]
fn rejections_follow_rate_limit_then_access_then_enabled_then_version() {
    let disabled = || {
        let mut setup = setup();
        setup.config.enabled = false;
        setup
    };
    let strict = || {
        let mut setup = setup();
        setup.min_viewer_minor = 3;
        setup
    };
    let cases = [
        (setup(), None, RejectReason::NotAllowed),
        (setup(), Some(stranger()), RejectReason::NotAllowed),
        (disabled(), Some(alice()), RejectReason::HostDisabled),
        (disabled(), None, RejectReason::NotAllowed),
        (strict(), Some(bob()), RejectReason::ViewerTooOld),
    ];
    for (setup, peer, expected) in cases {
        let mut host = Host::with(setup);
        host.connect(1, peer);
        let out = host.hello(1, hello(Purpose::Session));
        assert_eq!(reject_reason(&out, 1), Some(expected));
        assert!(closes(&out, 1));
    }
}

#[test]
fn a_sixth_handshake_within_a_second_is_rate_limited_without_asking_whois() {
    let mut host = Host::new();
    for conn in 1..=6 {
        let out = host.feed(HostSignal::Accepted {
            conn: ConnId(conn),
            remote: remote(1),
            device: device(conn),
            exporter: [0; 32],
        });
        let asked = out
            .iter()
            .any(|command| matches!(command, HostCommand::WhoIs { .. }));
        assert_eq!(asked, conn <= 5, "connection {conn}");
    }
    let out = host.hello(6, hello(Purpose::Probe));
    assert_eq!(reject_reason(&out, 6), Some(RejectReason::RateLimited));
}

#[test]
fn messages_that_arrive_before_whois_wait_for_its_answer() {
    let mut host = Host::new();
    host.feed(HostSignal::Accepted {
        conn: ConnId(1),
        remote: remote(1),
        device: device(1),
        exporter: [1; 32],
    });
    assert_eq!(host.hello(1, hello(Purpose::Session)), []);
    assert_eq!(host.start(1, Start::default()), []);
    let out = host.feed(HostSignal::WhoIs {
        conn: ConnId(1),
        peer: Some(alice()),
    });
    assert!(!welcome(&out, 1).resumed);
    assert!(request(&out).is_some());
}

#[test]
fn the_welcome_describes_the_host_without_a_busy_session() {
    let mut host = Host::new();
    host.connect(1, Some(bob()));
    let welcome = welcome(&host.hello(1, hello(Purpose::Probe)), 1);
    assert_eq!(welcome.host_name, "Mac mini");
    assert_eq!(welcome.host_os, i32::from(Os::Macos));
    assert_eq!(welcome.stable_node_id, "nHOST1");
    assert_eq!(welcome.role, i32::from(Role::Control));
    assert_eq!(welcome.displays.len(), 2);
    assert!(
        welcome
            .displays
            .iter()
            .all(|display| display.kind == i32::from(DisplayKind::Physical))
    );
    assert!(welcome.encode_caps.is_some_and(|caps| !caps.caps.is_empty()));
    assert!(welcome.features.contains(&i32::from(Feature::Files)));
    assert!(welcome.busy.is_none());
    assert!(!welcome.biometric_required && !welcome.resumed);
}

#[test]
fn a_view_grant_or_a_missing_input_permission_welcomes_with_the_view_role() {
    let mut host = Host::new();
    host.connect(1, Some(carol()));
    assert_eq!(
        welcome(&host.hello(1, hello(Purpose::Probe)), 1).role,
        i32::from(Role::View)
    );
    let mut host = Host::new();
    host.feed(HostSignal::System(missing_input()));
    host.connect(1, Some(alice()));
    let welcome = welcome(&host.hello(1, hello(Purpose::Probe)), 1);
    assert_eq!(welcome.role, i32::from(Role::View));
    assert_eq!(
        welcome.conditions,
        [i32::from(wire::HostCondition::InputPermissionMissing)]
    );
}

#[test]
fn a_probe_is_closed_by_the_host_two_seconds_after_its_welcome() {
    for purpose in [Purpose::Probe, Purpose::Unspecified] {
        let mut host = Host::new();
        host.connect(1, Some(alice()));
        host.hello(1, hello(purpose));
        assert!(!closes(&host.advance_us(1_999_999), 1));
        assert!(closes(&host.advance_us(1), 1));
    }
}

#[test]
fn a_watcher_gets_presence_and_the_seventeenth_closes_the_oldest() {
    let mut host = Host::new();
    for conn in 1..=16 {
        host.connect(conn, Some(alice()));
        let out = host.hello(conn, hello(Purpose::Watch));
        assert!(matches!(
            sent(&out, conn).as_slice(),
            [server_message::Msg::Welcome(_), server_message::Msg::Presence(_)]
        ));
        assert!(!out.iter().any(|command| matches!(command, HostCommand::Close(_))));
    }
    host.advance_us(1_000_000);
    host.connect(17, Some(alice()));
    let out = host.hello(17, hello(Purpose::Watch));
    assert!(closes(&out, 1));
    assert!(!closes(&out, 2));
}

#[test]
fn watchers_hear_about_sessions_conditions_and_input_at_most_every_800_ms() {
    let mut host = Host::new();
    host.connect(9, Some(bob()));
    host.hello(9, hello(Purpose::Watch));
    let presence = |out: &[HostCommand]| {
        sent(out, 9).into_iter().find_map(|msg| match msg {
            server_message::Msg::Presence(presence) => Some(presence),
            _ => None,
        })
    };
    let busy = presence(&host.session(1)).expect("presence after the session starts");
    let session = busy.busy.expect("busy");
    assert_eq!(
        (session.device_name.as_str(), session.user_name.as_str()),
        ("iPad", "Alice")
    );
    assert!(!session.can_take_over);
    assert_eq!(session.role, i32::from(Role::Control));
    let first = presence(&host.feed(HostSignal::InputApplied(1))).expect("first input");
    assert_eq!(first.input_seq, 1);
    assert!(presence(&host.feed(HostSignal::InputApplied(2))).is_none());
    host.advance_us(799_999);
    let later = presence(&host.advance_us(1)).expect("throttled input");
    assert_eq!(later.input_seq, 2);
    let locked = presence(&host.feed(HostSignal::System(condition(HostCondition::LockedUnviewable))));
    assert_eq!(
        locked.unwrap().conditions,
        [i32::from(wire::HostCondition::LockedUnviewable)]
    );
}

#[test]
fn a_session_hello_prepares_its_display_only_while_nothing_else_runs() {
    let mut host = Host::new();
    host.connect(1, Some(alice()));
    let out = host.hello(
        1,
        Hello {
            prepare_display_id: 2,
            ..hello(Purpose::Session)
        },
    );
    assert!(out.contains(&HostCommand::Stream(StreamOp::Prepare(2))));
    assert!(
        host.feed(HostSignal::Closed(ConnId(1)))
            .contains(&HostCommand::Stream(StreamOp::Stop))
    );
    host.session(2);
    host.connect(3, Some(alice()));
    let out = host.hello(3, hello(Purpose::Session));
    assert!(
        !out.iter()
            .any(|command| matches!(command, HostCommand::Stream(StreamOp::Prepare(_))))
    );
    let mut idle = Host::new();
    idle.connect(4, Some(alice()));
    let watch = idle.hello(4, hello(Purpose::Watch));
    assert!(
        !watch
            .iter()
            .any(|command| matches!(command, HostCommand::Stream(_)))
    );
}

#[test]
fn only_owners_receive_the_directory_on_any_welcomed_connection() {
    let mut host = Host::new();
    host.connect(1, Some(alice()));
    host.hello(1, hello(Purpose::Probe));
    let request = client_message::Msg::DirectoryRequest(DirectoryRequest::default());
    assert!(
        host.client(1, request.clone())
            .contains(&HostCommand::FetchDirectory(ConnId(1)))
    );
    let directory = wire::Directory {
        entries: vec![DirectoryEntry {
            name: "Gaming PC".to_owned(),
            ..DirectoryEntry::default()
        }],
    };
    let out = host.feed(HostSignal::DirectoryFetched {
        conn: ConnId(1),
        directory: directory.clone(),
    });
    assert_eq!(sent(&out, 1), [server_message::Msg::Directory(directory)]);
    host.connect(2, Some(bob()));
    host.hello(2, hello(Purpose::Probe));
    let out = host.client(2, request.clone());
    assert_eq!(
        sent(&out, 2),
        [server_message::Msg::Directory(wire::Directory::default())]
    );
    host.connect(3, Some(alice()));
    host.hello(3, hello(Purpose::Watch));
    assert!(
        host.client(3, request.clone())
            .contains(&HostCommand::FetchDirectory(ConnId(3)))
    );
    host.connect(4, Some(bob()));
    host.hello(4, hello(Purpose::Watch));
    assert_eq!(
        sent(&host.client(4, request), 4),
        [server_message::Msg::Directory(wire::Directory::default())]
    );
}

#[test]
fn messages_before_hello_are_ignored() {
    let mut host = Host::new();
    host.connect(1, Some(alice()));
    assert_eq!(host.start(1, Start::default()), []);
    assert_eq!(
        host.client(
            1,
            client_message::Msg::DirectoryRequest(DirectoryRequest::default())
        ),
        []
    );
}
