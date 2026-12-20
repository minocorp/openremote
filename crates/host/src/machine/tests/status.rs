use openremote_media::{ClipboardFormat, HostCondition};
use openremote_proto::ipc::{FailedReason, Readiness, SetupStep};
use openremote_proto::wire::{
    ClipboardOffer, FileEntry, FileList, FileOffer, FileRefusal, HostEvent, client_message, host_event,
    server_message,
};

use super::*;
use crate::control::{Reply, Request};
use crate::machine::{ClipboardOp, Pull};
use crate::uploads::UploadOp;

fn status(out: &[HostCommand]) -> Option<openremote_proto::ipc::HostStatus> {
    out.iter().rev().find_map(|command| match command {
        HostCommand::Status(status) => Some(status.clone()),
        _ => None,
    })
}

fn control(host: &mut Host, request: Request) -> Vec<HostCommand> {
    host.feed(HostSignal::Control {
        ticket: 3,
        request,
        unix_s: 1_700_000_000,
    })
}

fn reply(out: &[HostCommand]) -> Option<Reply> {
    out.iter().find_map(|command| match command {
        HostCommand::Reply { ticket: 3, reply } => Some(reply.clone()),
        _ => None,
    })
}

fn offer(out: &[HostCommand]) -> Option<ClipboardOffer> {
    out.iter().find_map(|command| match command {
        HostCommand::Event(HostEvent {
            event: Some(host_event::Event::ClipboardOffer(offer)),
        }) => Some(offer.clone()),
        _ => None,
    })
}

#[test]
fn status_reports_readiness_session_and_pairing() {
    let mut host = Host::with(setup());
    let out = host.feed(HostSignal::System(missing_input()));
    let ready = status(&out).unwrap();
    assert_eq!(ready.readiness, i32::from(Readiness::ViewOnly));
    assert_eq!(ready.pending_steps, [i32::from(SetupStep::InputPermission)]);
    assert!(ready.pairing_url.starts_with("openremote://pair?"));
    let out = host.feed(HostSignal::TailnetDown);
    assert_eq!(
        status(&out).unwrap().readiness,
        i32::from(Readiness::WaitingForTailnet)
    );
    let mut host = Host::new();
    let current = status(&host.session(1)).unwrap().current.unwrap();
    assert_eq!(
        (current.device_name.as_str(), current.user_name.as_str()),
        ("iPad", "Alice")
    );
}

#[test]
fn status_is_published_only_when_something_changed() {
    let mut host = Host::new();
    host.feed(HostSignal::Tick);
    assert!(status(&host.feed(HostSignal::Tick)).is_none());
    assert!(status(&host.feed(HostSignal::System(condition(HostCondition::LockedUnviewable)))).is_some());
}

#[test]
fn a_host_without_encoders_reports_no_hardware_encoder() {
    let mut setup = setup();
    setup.caps.encode.clear();
    let mut host = Host::with(setup);
    let out = control(&mut host, Request::Subscribe);
    let Some(Reply::Status(status)) = reply(&out) else {
        panic!("no status reply in {out:?}");
    };
    assert_eq!(
        status.unsupported,
        i32::from(openremote_proto::ipc::UnsupportedReason::NoHardwareEncoder)
    );
    assert_eq!(status.readiness, i32::from(Readiness::Unsupported));
}

#[test]
fn control_requests_reply_or_defer_to_the_runtime() {
    let mut host = Host::new();
    let out = control(
        &mut host,
        Request::SetHostSettings(openremote_proto::ipc::HostSettings {
            require_biometric: true,
            lock_on_end: false,
        }),
    );
    assert_eq!(reply(&out), Some(Reply::Done));
    assert!(out.iter().any(|command| matches!(
        command,
        HostCommand::Save(crate::machine::Save::Config(config)) if config.require_biometric && !config.lock_on_end
    )));
    let out = control(&mut host, Request::RunSetupStep(SetupStep::ScreenPermission));
    assert_eq!(
        out.first(),
        Some(&HostCommand::RunSetup {
            ticket: 3,
            step: SetupStep::ScreenPermission
        })
    );
    assert_eq!(
        control(&mut host, Request::GetDiagnostics).first(),
        Some(&HostCommand::Diagnostics { ticket: 3 })
    );
    let not_found = Reply::Failed {
        reason: FailedReason::NotFound,
        detail: String::new(),
    };
    assert_eq!(
        reply(&control(&mut host, Request::EndSession)),
        Some(not_found.clone())
    );
    assert_eq!(
        reply(&control(
            &mut host,
            Request::RemoveApprovedDevice { key: [4; 32] }
        )),
        Some(not_found)
    );
}

#[test]
fn conditions_reach_the_session_as_events() {
    let mut host = Host::new();
    host.session(1);
    let out = host.feed(HostSignal::System(condition(HostCondition::LockedUnviewable)));
    assert!(out.iter().any(|command| matches!(
        command,
        HostCommand::Event(HostEvent {
            event: Some(host_event::Event::ConditionsChanged(changed))
        }) if changed.conditions == [i32::from(wire::HostCondition::LockedUnviewable)]
    )));
}

#[test]
fn host_clipboard_changes_are_offered_to_control_sessions_only() {
    let formats = vec![ClipboardFormat::Text, ClipboardFormat::Png];
    let mut host = Host::new();
    host.session(1);
    let offered = offer(&host.feed(HostSignal::ClipboardChanged(formats.clone()))).unwrap();
    assert_eq!(offered.formats.len(), 2);
    let mut plain = Host::new();
    plain.connect(1, Some(alice()));
    plain.hello(
        1,
        Hello {
            features: Vec::new(),
            ..hello(Purpose::Session)
        },
    );
    let out = plain.start(1, Start::default());
    plain.started(&out);
    let offered = offer(&plain.feed(HostSignal::ClipboardChanged(formats.clone()))).unwrap();
    assert_eq!(offered.formats, [i32::from(wire::ClipboardFormat::Text)]);
    let mut view = Host::new();
    view.session_with(1, carol(), Configure::default());
    assert!(offer(&view.feed(HostSignal::ClipboardChanged(formats))).is_none());
}

#[test]
fn pulls_are_served_only_for_the_current_offer_of_the_control_session() {
    let mut host = Host::new();
    host.session(1);
    let offered = offer(&host.feed(HostSignal::ClipboardChanged(vec![ClipboardFormat::Text]))).unwrap();
    let serve = |host: &mut Host, conn: u64, pull: Pull| {
        host.feed(HostSignal::Pull {
            conn: ConnId(conn),
            ticket: 11,
            pull,
        })
    };
    let cases = [
        (1, offered.offer_id, ClipboardFormat::Text, true),
        (1, offered.offer_id, ClipboardFormat::Html, false),
        (1, offered.offer_id + 1, ClipboardFormat::Text, false),
        (2, offered.offer_id, ClipboardFormat::Text, false),
    ];
    for (conn, offer_id, format, allowed) in cases {
        let out = serve(&mut host, conn, Pull::Clipboard { offer_id, format });
        assert_eq!(out, [HostCommand::Serve { ticket: 11, allowed }]);
    }
    let out = serve(
        &mut host,
        1,
        Pull::File {
            transfer_id: offered.offer_id,
        },
    );
    assert_eq!(
        out,
        [HostCommand::Serve {
            ticket: 11,
            allowed: false
        }]
    );
}

#[test]
fn a_viewer_clipboard_offer_becomes_a_promise() {
    let mut host = Host::new();
    host.session(1);
    let out = host.client(
        1,
        client_message::Msg::ClipboardOffer(ClipboardOffer {
            offer_id: 5,
            formats: vec![i32::from(wire::ClipboardFormat::Text), 99],
        }),
    );
    assert_eq!(
        out,
        [HostCommand::Clipboard(ClipboardOp::Promise {
            conn: ConnId(1),
            offer_id: 5,
            formats: vec![ClipboardFormat::Text]
        })]
    );
}

#[test]
fn file_offers_are_pulled_only_from_control_sessions() {
    let files = FileList {
        transfer_id: 8,
        entries: vec![FileEntry {
            path: "report.pdf".to_owned(),
            size: 10,
            directory: false,
        }],
    };
    let offer = client_message::Msg::FileOffer(FileOffer {
        files: Some(files.clone()),
    });
    let mut host = Host::new();
    host.session(1);
    host.client(1, offer.clone());
    let out = host.feed(HostSignal::DownloadsMeasured {
        transfer_id: files.transfer_id,
        free_bytes: None,
    });
    assert!(matches!(
        sent(&out, 1).as_slice(),
        [server_message::Msg::FileOfferAnswer(answer)] if answer.accepted && answer.transfer_id == 8
    ));
    assert!(out.contains(&HostCommand::Upload(UploadOp::List {
        transfer_id: files.transfer_id,
        folder: PathBuf::from(DOWNLOADS),
    })));
    let mut view = Host::new();
    view.session_with(1, carol(), Configure::default());
    let out = view.client(1, offer);
    assert!(matches!(
        sent(&out, 1).as_slice(),
        [server_message::Msg::FileOfferAnswer(answer)] if answer.refusal == i32::from(FileRefusal::NotAllowed)
    ));
    assert!(
        !out.iter()
            .any(|command| matches!(command, HostCommand::Upload(_)))
    );
}
