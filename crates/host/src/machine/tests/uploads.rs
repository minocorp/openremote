use openremote_proto::wire::{
    FileEntry, FileList, FileOffer, FileOfferAnswer, FileRefusal, FileRequest, Goodbye,
};

use super::*;
use crate::control::Request;
use crate::uploads::{FetchEnd, Fetched, UploadOp};

const TRANSFER: u64 = 4;

type Ending = fn(&mut Host) -> Vec<HostCommand>;
const RECEIVED: u64 = 4_096;

fn report() -> PathBuf {
    PathBuf::from(DOWNLOADS).join("report.pdf")
}

fn offer() -> client_message::Msg {
    offer_of(TRANSFER, 10_000)
}

fn offer_of(transfer_id: u64, size: u64) -> client_message::Msg {
    client_message::Msg::FileOffer(FileOffer {
        files: Some(FileList {
            transfer_id,
            entries: vec![FileEntry {
                path: "report.pdf".to_owned(),
                size,
                directory: false,
            }],
        }),
    })
}

fn measured(transfer_id: u64, free_bytes: Option<u64>) -> HostSignal {
    HostSignal::DownloadsMeasured {
        transfer_id,
        free_bytes,
    }
}

fn answers(out: &[HostCommand]) -> Vec<FileOfferAnswer> {
    sent(out, 1)
        .into_iter()
        .filter_map(|msg| match msg {
            server_message::Msg::FileOfferAnswer(answer) => Some(answer),
            _ => None,
        })
        .collect()
}

fn refused(transfer_id: u64, refusal: FileRefusal) -> FileOfferAnswer {
    FileOfferAnswer {
        transfer_id,
        accepted: false,
        refusal: i32::from(refusal),
    }
}

fn uploads(out: &[HostCommand]) -> Vec<UploadOp> {
    out.iter()
        .filter_map(|command| match command {
            HostCommand::Upload(op) => Some(op.clone()),
            _ => None,
        })
        .collect()
}

fn fetch(conn: u64, offset: u64) -> UploadOp {
    UploadOp::Fetch {
        conn: ConnId(conn),
        request: FileRequest {
            transfer_id: TRANSFER,
            index: 0,
            offset,
        },
        path: report(),
    }
}

fn lost_on(conn: u64) -> HostSignal {
    HostSignal::Fetched(Fetched {
        conn: ConnId(conn),
        transfer_id: TRANSFER,
        index: 0,
        received: RECEIVED,
        end: FetchEnd::Broken { link_closed: true },
    })
}

fn uploading(host: &mut Host) -> Vec<u8> {
    let token = session_started(&host.session(1), 1).resume_token.to_vec();
    host.client(1, offer());
    host.feed(measured(TRANSFER, None));
    let out = host.feed(HostSignal::DownloadsListed {
        transfer_id: TRANSFER,
        names: Vec::new(),
    });
    assert_eq!(uploads(&out), [fetch(1, 0)]);
    token
}

#[test]
fn an_offer_is_answered_only_once_the_downloads_folder_is_measured() {
    let mut host = Host::new();
    host.session(1);
    let out = host.client(1, offer());
    assert_eq!(answers(&out), []);
    assert_eq!(
        uploads(&out),
        [UploadOp::Measure {
            transfer_id: TRANSFER,
            folder: PathBuf::from(DOWNLOADS),
        }]
    );
    let out = host.feed(measured(TRANSFER, Some(10_000)));
    assert_eq!(
        answers(&out),
        [FileOfferAnswer {
            transfer_id: TRANSFER,
            accepted: true,
            refusal: 0,
        }]
    );
    assert_eq!(
        uploads(&out),
        [UploadOp::List {
            transfer_id: TRANSFER,
            folder: PathBuf::from(DOWNLOADS),
        }]
    );
}

#[test]
fn an_offer_larger_than_the_free_space_is_refused_and_nothing_is_fetched() {
    let mut host = Host::new();
    host.session(1);
    host.client(1, offer());
    let out = host.feed(measured(TRANSFER, Some(9_999)));
    assert_eq!(answers(&out), [refused(TRANSFER, FileRefusal::NoSpace)]);
    assert_eq!(uploads(&out), []);
}

#[test]
fn an_offer_that_fits_alone_but_not_beside_the_upload_still_running_is_refused_for_space() {
    let mut host = Host::new();
    uploading(&mut host);
    host.client(1, offer_of(TRANSFER + 1, 6_000));
    let out = host.feed(measured(TRANSFER + 1, Some(15_000)));
    assert_eq!(answers(&out), [refused(TRANSFER + 1, FileRefusal::NoSpace)]);
    host.client(1, offer_of(TRANSFER + 2, 5_000));
    let out = host.feed(measured(TRANSFER + 2, Some(15_000)));
    assert!(answers(&out).iter().all(|answer| answer.accepted));
}

#[test]
fn a_measurement_that_arrives_after_the_session_ended_answers_nothing() {
    let mut host = Host::new();
    host.session(1);
    host.client(1, offer());
    host.client(1, client_message::Msg::Goodbye(Goodbye::default()));
    let out = host.feed(measured(TRANSFER, Some(1_000_000)));
    assert_eq!(answers(&out), []);
    assert_eq!(uploads(&out), []);
}

fn resume(host: &mut Host, conn: u64, token: Vec<u8>) -> Vec<HostCommand> {
    host.connect_as(conn, device(1), Some(alice()));
    host.hello(
        conn,
        Hello {
            resume_token: token.into(),
            ..hello(Purpose::Session)
        },
    )
}

#[test]
fn an_upload_cut_by_a_dropped_connection_continues_from_its_offset_on_the_resumed_one() {
    let mut host = Host::new();
    let token = uploading(&mut host);
    assert_eq!(uploads(&host.feed(HostSignal::Closed(ConnId(1)))), []);
    assert_eq!(uploads(&host.feed(lost_on(1))), []);
    let out = resume(&mut host, 2, token);
    assert!(welcome(&out, 2).resumed);
    assert_eq!(uploads(&out), [fetch(2, RECEIVED)]);
}

#[test]
fn an_upload_whose_failure_arrives_before_the_close_still_waits_for_the_resume() {
    let mut host = Host::new();
    let token = uploading(&mut host);
    assert_eq!(uploads(&host.feed(lost_on(1))), []);
    host.feed(HostSignal::Closed(ConnId(1)));
    assert_eq!(uploads(&resume(&mut host, 2, token)), [fetch(2, RECEIVED)]);
}

#[test]
fn a_resume_while_the_old_connection_lingers_moves_the_upload_to_the_new_connection() {
    let mut host = Host::new();
    let token = uploading(&mut host);
    let out = resume(&mut host, 2, token);
    assert!(closes(&out, 1));
    assert_eq!(uploads(&out), []);
    assert_eq!(uploads(&host.feed(lost_on(1))), [fetch(2, RECEIVED)]);
}

#[test]
fn every_real_end_of_the_session_discards_the_partial_upload() {
    let endings: [(&str, Ending); 4] = [
        ("the resume window closes", |host| {
            host.feed(HostSignal::Closed(ConnId(1)));
            host.feed(lost_on(1));
            host.advance_us(30_000_000)
        }),
        ("the viewer says goodbye", |host| {
            host.client(1, client_message::Msg::Goodbye(Goodbye::default()))
        }),
        ("the host ends it", |host| {
            host.feed(HostSignal::Control {
                ticket: 1,
                request: Request::EndSession,
                unix_s: 1_700_000_000,
            })
        }),
        ("another device takes over", |host| {
            host.connect(2, Some(alice()));
            host.hello(2, hello(Purpose::Session));
            host.start(
                2,
                Start {
                    take_over: true,
                    ..Start::default()
                },
            )
        }),
    ];
    for (ending, end) in endings {
        let mut host = Host::new();
        uploading(&mut host);
        assert_eq!(
            uploads(&end(&mut host)),
            [UploadOp::Discard(report())],
            "{ending}"
        );
        assert_eq!(uploads(&host.feed(lost_on(1))), [], "{ending}");
    }
}

#[test]
fn a_fresh_session_after_the_resume_window_does_not_pick_up_the_old_upload() {
    let mut host = Host::new();
    let token = uploading(&mut host);
    host.feed(HostSignal::Closed(ConnId(1)));
    host.feed(lost_on(1));
    host.advance_us(30_000_000);
    let out = resume(&mut host, 2, token);
    assert!(!welcome(&out, 2).resumed);
    let mut out = host.start(2, Start::default());
    out.extend(host.started(&out));
    assert!(host.harness.machine().session.is_some());
    assert_eq!(uploads(&out), []);
    assert_eq!(uploads(&host.feed(lost_on(1))), []);
    let late = host.feed(HostSignal::DownloadsListed {
        transfer_id: TRANSFER,
        names: Vec::new(),
    });
    assert_eq!(uploads(&late), []);
}
