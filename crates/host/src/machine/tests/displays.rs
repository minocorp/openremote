use openremote_media::{DisplayMode, Size};
use openremote_proto::wire::{Configure, Goodbye, HostEvent, client_message, host_event};

use super::*;
use crate::machine::{DisplayOp, Save, VirtualPurpose};
use crate::media::MediaSignal;

fn display_ops(out: &[HostCommand]) -> Vec<DisplayOp> {
    out.iter()
        .filter_map(|command| match command {
            HostCommand::Display(op) => Some(*op),
            _ => None,
        })
        .collect()
}

fn window(follow_window: bool, separate_display: bool) -> Configure {
    Configure {
        window_size: Some(wire::Size {
            width: 1_000,
            height: 700,
        }),
        window_scale_milli: 2_000,
        follow_window,
        separate_display,
        ..Configure::default()
    }
}

fn window_mode() -> DisplayMode {
    DisplayMode {
        pixel_size: Size::new(2_000, 1_400),
        scale_milli: 2_000,
        refresh_millihz: 120_000,
    }
}

fn shown(host: &mut Host, out: &[HostCommand]) -> Vec<HostCommand> {
    host.feed(HostSignal::FirstFrameSent(request(out).unwrap().epoch))
}

fn configure(host: &mut Host, conn: u64, configure: Configure) -> Vec<HostCommand> {
    host.client(conn, client_message::Msg::Configure(configure))
}

fn virtual_display(id: u32) -> DisplayInfo {
    DisplayInfo {
        id,
        name: "Virtual Display".to_owned(),
        pixel_size: window_mode().pixel_size,
        logical_size: Size::new(1_000, 700),
        origin: Point { x: 6_400, y: 0 },
        is_primary: false,
        is_virtual: true,
        ..built_in()
    }
}

#[test]
fn a_session_starts_on_the_requested_display_or_falls_back_to_the_primary() {
    for (display_id, expected) in [(0, 1), (2, 2), (77, 1)] {
        let mut host = Host::new();
        let out = host.session_with(
            1,
            alice(),
            Configure {
                display_id,
                ..Configure::default()
            },
        );
        assert_eq!(request(&out).unwrap().display, expected);
    }
}

#[test]
fn display_changes_are_announced_and_a_resized_source_restarts_the_stream() {
    let mut host = Host::new();
    let first = request(&host.session(1)).unwrap().epoch;
    let renamed = DisplayInfo {
        name: "Renamed".to_owned(),
        ..built_in()
    };
    let out = host.feed(HostSignal::Displays(vec![renamed.clone(), external()]));
    assert!(out.iter().any(|command| matches!(
        command,
        HostCommand::Event(HostEvent {
            event: Some(host_event::Event::DisplaysChanged(_))
        })
    )));
    assert!(request(&out).is_none());
    let resized = DisplayInfo {
        pixel_size: Size::new(1_920, 1_200),
        ..renamed
    };
    let out = host.feed(HostSignal::Displays(vec![resized, external()]));
    let restarted = request(&out).unwrap();
    assert!(restarted.epoch > first);
    assert!(out.contains(&HostCommand::Stream(StreamOp::Stop)));
}

#[test]
fn configure_from_a_view_session_or_another_connection_is_ignored() {
    let mut host = Host::new();
    host.session_with(1, carol(), Configure::default());
    assert_eq!(
        configure(
            &mut host,
            1,
            Configure {
                display_id: 2,
                ..Configure::default()
            }
        ),
        []
    );
    let mut host = Host::new();
    host.session(1);
    host.connect(2, Some(alice()));
    host.hello(2, hello(Purpose::Probe));
    assert_eq!(
        configure(
            &mut host,
            2,
            Configure {
                display_id: 2,
                ..Configure::default()
            }
        ),
        []
    );
}

#[test]
fn configure_switches_display_or_fps_with_a_new_epoch_and_forwards_data_saver() {
    let mut host = Host::new();
    let first = request(&host.session(1)).unwrap().epoch;
    let out = configure(
        &mut host,
        1,
        Configure {
            display_id: 2,
            ..Configure::default()
        },
    );
    let moved = request(&out).unwrap();
    assert_eq!(moved.display, 2);
    assert!(moved.epoch > first);
    host.started(&out);
    let out = configure(
        &mut host,
        1,
        Configure {
            display_id: 2,
            max_fps: 30,
            ..Configure::default()
        },
    );
    assert_eq!(request(&out).unwrap().fps, 30);
    host.started(&out);
    let out = configure(
        &mut host,
        1,
        Configure {
            display_id: 2,
            max_fps: 30,
            data_saver: true,
            ..Configure::default()
        },
    );
    assert_eq!(out, [HostCommand::Media(MediaSignal::DataSaver(true))]);
}

#[test]
fn follow_window_waits_for_the_first_frame_and_the_journal_before_changing_the_mode() {
    let mut host = Host::new();
    let out = host.session_with(1, alice(), window(true, false));
    assert_eq!(display_ops(&out), []);
    assert_eq!(display_ops(&shown(&mut host, &out)), [DisplayOp::WriteJournal]);
    assert_eq!(
        display_ops(&host.feed(HostSignal::Journaled(true))),
        [DisplayOp::SetMode(1, window_mode())]
    );
    let out = host.client(1, client_message::Msg::Goodbye(Goodbye {}));
    assert!(display_ops(&out).contains(&DisplayOp::RestoreJournal));
}

#[test]
fn a_journal_that_cannot_be_written_blocks_the_change() {
    let mut host = Host::new();
    let out = host.session_with(1, alice(), window(true, false));
    shown(&mut host, &out);
    assert_eq!(display_ops(&host.feed(HostSignal::Journaled(false))), []);
    let out = host.client(1, client_message::Msg::Goodbye(Goodbye {}));
    assert!(!display_ops(&out).contains(&DisplayOp::RestoreJournal));
}

#[test]
fn follow_window_is_not_applied_for_view_sessions() {
    let mut host = Host::new();
    let out = host.session_with(1, carol(), window(true, true));
    assert_eq!(display_ops(&shown(&mut host, &out)), []);
}

#[test]
fn separate_display_moves_the_stream_to_a_session_virtual_display() {
    let mut host = Host::new();
    let out = host.session_with(1, alice(), window(false, true));
    assert_eq!(display_ops(&shown(&mut host, &out)), [DisplayOp::WriteJournal]);
    assert_eq!(
        display_ops(&host.feed(HostSignal::Journaled(true))),
        [DisplayOp::CreateVirtual(window_mode(), VirtualPurpose::Session)]
    );
    host.feed(HostSignal::Displays(vec![
        built_in(),
        external(),
        virtual_display(100),
    ]));
    let out = host.feed(HostSignal::VirtualCreated {
        purpose: VirtualPurpose::Session,
        result: Ok(100),
    });
    assert_eq!(display_ops(&out), [DisplayOp::JournalVirtual(Some(100))]);
    assert_eq!(request(&out).unwrap().display, 100);
    let welcome = welcome(
        &{
            host.connect(2, Some(alice()));
            host.hello(2, hello(Purpose::Probe))
        },
        2,
    );
    let kinds: Vec<i32> = welcome.displays.iter().map(|display| display.kind).collect();
    assert_eq!(
        kinds,
        [
            wire::DisplayKind::Physical,
            wire::DisplayKind::Physical,
            wire::DisplayKind::SessionVirtual
        ]
        .map(i32::from)
    );
    host.started(&out);
    let out = configure(&mut host, 1, window(false, false));
    assert_eq!(
        display_ops(&out),
        [DisplayOp::Destroy(100), DisplayOp::JournalVirtual(None)]
    );
    assert_eq!(request(&out).unwrap().display, 1);
}

#[test]
fn a_journal_left_by_a_crash_is_restored_at_startup() {
    let mut host = Host::new();
    let out = host.feed(HostSignal::Started { journal: true });
    assert!(display_ops(&out).contains(&DisplayOp::RestoreJournal));
    let mut host = Host::new();
    let out = host.feed(HostSignal::Started { journal: false });
    assert!(!display_ops(&out).contains(&DisplayOp::RestoreJournal));
}

#[test]
fn a_headless_host_keeps_a_resident_virtual_display_and_remembers_its_fitted_size() {
    let mut setup = setup();
    setup.displays = Vec::new();
    let mut host = Host::with(setup);
    let out = host.feed(HostSignal::Started { journal: false });
    let resident_mode = HostConfig::default().resident_mode();
    assert!(display_ops(&out).contains(&DisplayOp::CreateVirtual(resident_mode, VirtualPurpose::Resident)));
    host.feed(HostSignal::Displays(vec![virtual_display(50)]));
    host.feed(HostSignal::VirtualCreated {
        purpose: VirtualPurpose::Resident,
        result: Ok(50),
    });
    host.connect(1, Some(alice()));
    let probe = welcome(&host.hello(1, hello(Purpose::Probe)), 1);
    assert_eq!(
        probe.displays[0].kind,
        i32::from(wire::DisplayKind::ResidentVirtual)
    );
    let out = host.session_with(2, alice(), window(true, false));
    let out = shown(&mut host, &out);
    assert_eq!(display_ops(&out), [DisplayOp::ResizeVirtual(50, window_mode())]);
    assert!(out.iter().any(|command| matches!(
        command,
        HostCommand::Save(Save::Config(config)) if config.resident_display.is_some()
    )));
    let out = host.feed(HostSignal::Displays(vec![built_in(), virtual_display(50)]));
    assert!(display_ops(&out).contains(&DisplayOp::Destroy(50)));
}
