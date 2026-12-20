use std::path::Path;
use std::time::Duration;

use openremote_testkit::{FakeClock, Harness};

use super::*;

const RICH: Abilities = Abilities {
    control: true,
    rich: true,
    files: true,
};

fn harness(abilities: Abilities) -> Harness<Transfers> {
    let mut harness = Harness::new(Transfers::default(), FakeClock::starting_at(0), |_| {
        TransferEvent::Tick
    });
    harness.feed(TransferEvent::Enable(abilities));
    harness
}

fn offered(actions: &[TransferAction]) -> Option<wire::ClipboardOffer> {
    actions.iter().find_map(|action| match action {
        TransferAction::Control(wire::client_message::Msg::ClipboardOffer(offer)) => Some(offer.clone()),
        _ => None,
    })
}

fn request(offer_id: u64, format: ClipboardFormat) -> TransferEvent {
    TransferEvent::ClipboardRequested {
        stream: 9,
        request: wire::ClipboardRequest {
            offer_id,
            format: format.to_wire(),
        },
    }
}

fn file_list() -> wire::FileList {
    let entry = |path: &str, size, directory| wire::FileEntry {
        path: path.into(),
        size,
        directory,
    };
    wire::FileList {
        transfer_id: 40,
        entries: vec![
            entry("Report.pdf", 100, false),
            entry("Photos", 0, true),
            entry("Photos/beach.png", 50, false),
            entry("../escape.sh", 1, false),
        ],
    }
}

fn host_files(harness: &mut Harness<Transfers>) {
    let offer = wire::ClipboardOffer {
        offer_id: 3,
        formats: to_wire(&[ClipboardFormat::Files]),
    };
    assert_eq!(
        harness.feed(TransferEvent::HostOffer(offer)),
        [TransferAction::PullFileList { offer_id: 3 }]
    );
    let actions = harness.feed(TransferEvent::FileListPulled {
        offer_id: 3,
        data: Some(Bytes::from(file_list().encode_to_vec())),
    });
    assert_eq!(actions, [TransferAction::IncomingFiles(file_list().entries)]);
}

fn listed(names: &[&str], free_bytes: Option<u64>) -> TransferEvent {
    TransferEvent::FolderListed {
        names: names.iter().map(|name| (*name).to_owned()).collect(),
        free_bytes,
    }
}

fn fetches(actions: &[TransferAction]) -> Vec<(u32, u64, PathBuf)> {
    actions
        .iter()
        .filter_map(|action| match action {
            TransferAction::Fetch {
                index, offset, dest, ..
            } => Some((*index, *offset, dest.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn being_in_control_watches_the_local_clipboard() {
    let mut harness = Harness::new(Transfers::default(), FakeClock::starting_at(0), |_| {
        TransferEvent::Tick
    });
    assert_eq!(
        harness.feed(TransferEvent::Enable(RICH)),
        [TransferAction::Watch(true)]
    );
    assert_eq!(harness.feed(TransferEvent::Enable(RICH)), []);
    assert_eq!(
        harness.feed(TransferEvent::Disable),
        [TransferAction::Watch(false)]
    );
    let view = Abilities {
        control: false,
        ..RICH
    };
    assert_eq!(harness.feed(TransferEvent::Enable(view)), []);
}

#[test]
fn a_local_copy_offers_formats_but_never_files() {
    let mut harness = harness(RICH);
    let formats = vec![
        ClipboardFormat::Png,
        ClipboardFormat::Files,
        ClipboardFormat::Text,
        ClipboardFormat::Html,
    ];
    let offer = offered(&harness.feed(TransferEvent::LocalCopied(formats))).unwrap();
    assert_eq!(offer.offer_id, 1);
    assert_eq!(
        known::<ClipboardFormat>(&offer.formats),
        [ClipboardFormat::Text, ClipboardFormat::Html, ClipboardFormat::Png]
    );
}

#[test]
fn without_rich_clipboard_support_only_text_is_offered() {
    let mut harness = harness(Abilities { rich: false, ..RICH });
    let offer = offered(&harness.feed(TransferEvent::LocalCopied(vec![
        ClipboardFormat::Html,
        ClipboardFormat::Text,
    ])))
    .unwrap();
    assert_eq!(known::<ClipboardFormat>(&offer.formats), [ClipboardFormat::Text]);
    assert_eq!(
        harness.feed(TransferEvent::LocalCopied(vec![ClipboardFormat::Png])),
        []
    );
}

#[test]
fn view_only_sessions_never_offer_the_clipboard() {
    let mut harness = harness(Abilities {
        control: false,
        ..RICH
    });
    assert_eq!(
        harness.feed(TransferEvent::LocalCopied(vec![ClipboardFormat::Text])),
        []
    );
    assert_eq!(
        harness.feed(TransferEvent::SendFiles(vec![PathBuf::from("/tmp/a")])),
        []
    );
}

#[test]
fn the_host_pulls_what_was_offered_and_nothing_else() {
    let mut harness = harness(RICH);
    harness.feed(TransferEvent::LocalCopied(vec![ClipboardFormat::Text]));
    assert_eq!(
        harness.feed(request(1, ClipboardFormat::Text)),
        [TransferAction::ServeClipboard {
            stream: 9,
            source: ClipSource::Backend(ClipboardFormat::Text)
        }]
    );
    for stale in [
        request(0, ClipboardFormat::Text),
        request(1, ClipboardFormat::Png),
    ] {
        assert_eq!(
            harness.feed(stale),
            [TransferAction::ServeClipboard {
                stream: 9,
                source: ClipSource::Refuse
            }]
        );
    }
}

#[test]
fn a_paste_button_offers_exactly_what_it_was_given() {
    let mut harness = harness(RICH);
    let text = ClipboardData::Text("hello".into());
    let offer = offered(&harness.feed(TransferEvent::Pasted(vec![text.clone()]))).unwrap();
    assert_eq!(
        harness.feed(request(offer.offer_id, ClipboardFormat::Text)),
        [TransferAction::ServeClipboard {
            stream: 9,
            source: ClipSource::Stash(text)
        }]
    );
}

#[test]
fn a_host_copy_is_promised_and_pulled_when_pasted() {
    let mut harness = harness(RICH);
    let offer = wire::ClipboardOffer {
        offer_id: 7,
        formats: to_wire(&[ClipboardFormat::Html, ClipboardFormat::Text]),
    };
    assert_eq!(
        harness.feed(TransferEvent::HostOffer(offer)),
        [TransferAction::Promise(vec![
            ClipboardFormat::Text,
            ClipboardFormat::Html
        ])]
    );
    assert_eq!(
        harness.feed(TransferEvent::PasteNeeded {
            paste: 1,
            format: ClipboardFormat::Html
        }),
        [TransferAction::Pull {
            paste: 1,
            offer_id: 7,
            format: ClipboardFormat::Html
        }]
    );
    assert_eq!(
        harness.feed(TransferEvent::Pulled {
            paste: 1,
            data: Some(Bytes::from_static(b"<b>hi</b>"))
        }),
        [TransferAction::Deliver {
            paste: 1,
            data: Some(ClipboardData::Html("<b>hi</b>".into()))
        }]
    );
    assert_eq!(
        harness.feed(TransferEvent::PasteNeeded {
            paste: 2,
            format: ClipboardFormat::Png
        }),
        [TransferAction::Deliver { paste: 2, data: None }]
    );
}

#[test]
fn a_paste_the_host_does_not_answer_within_ten_seconds_is_empty() {
    let mut harness = harness(RICH);
    harness.feed(TransferEvent::HostOffer(wire::ClipboardOffer {
        offer_id: 7,
        formats: to_wire(&[ClipboardFormat::Text]),
    }));
    harness.feed(TransferEvent::PasteNeeded {
        paste: 1,
        format: ClipboardFormat::Text,
    });
    assert_eq!(harness.advance(Duration::from_millis(9_999)), []);
    assert_eq!(
        harness.advance(Duration::from_millis(1)),
        [(10_000_000, TransferAction::Deliver { paste: 1, data: None })]
    );
    let late = harness.feed(TransferEvent::Pulled {
        paste: 1,
        data: Some(Bytes::from_static(b"late")),
    });
    assert_eq!(late, []);
}

#[test]
fn host_files_are_listed_then_fetched_one_by_one_into_safe_unique_names() {
    let mut harness = harness(RICH);
    host_files(&mut harness);
    let folder = Path::new("/Downloads");
    assert_eq!(
        harness.feed(TransferEvent::ReceiveFiles(folder.to_owned())),
        [TransferAction::ListFolder(folder.to_owned())]
    );
    let actions = harness.feed(listed(&["report.PDF"], None));
    assert_eq!(fetches(&actions), [(0, 0, folder.join("Report (2).pdf"))]);
    let actions = harness.feed(TransferEvent::Fetched {
        transfer_id: 40,
        index: 0,
        received: 100,
        complete: true,
    });
    assert!(actions.contains(&TransferAction::MakeDir(folder.join("Photos"))));
    assert_eq!(
        fetches(&actions),
        [(2, 0, folder.join("Photos").join("beach.png"))]
    );
    let actions = harness.feed(TransferEvent::Fetched {
        transfer_id: 40,
        index: 2,
        received: 50,
        complete: true,
    });
    assert_eq!(fetches(&actions), []);
    assert!(actions.contains(&TransferAction::Progress(TransferProgress {
        id: 40,
        incoming: true,
        name: "Report.pdf".into(),
        done_bytes: 150,
        total_bytes: 151,
        refusal: None
    })));
    assert_eq!(actions.last(), Some(&TransferAction::IncomingFiles(Vec::new())));
}

#[test]
fn a_download_that_does_not_fit_the_chosen_folder_is_refused_for_space_until_one_with_room_is_chosen() {
    let mut harness = harness(RICH);
    host_files(&mut harness);
    harness.feed(TransferEvent::ReceiveFiles(PathBuf::from("/small")));
    assert_eq!(
        harness.feed(listed(&[], Some(149))),
        [TransferAction::Progress(TransferProgress {
            id: 40,
            incoming: true,
            name: "Report.pdf".into(),
            done_bytes: 0,
            total_bytes: 151,
            refusal: Some(wire::FileRefusal::NoSpace)
        })]
    );
    assert_eq!(
        harness.feed(TransferEvent::ReceiveFiles(PathBuf::from("/big"))),
        [TransferAction::ListFolder(PathBuf::from("/big"))]
    );
    let actions = harness.feed(listed(&[], Some(150)));
    assert_eq!(fetches(&actions), [(0, 0, PathBuf::from("/big/Report.pdf"))]);
}

#[test]
fn an_interrupted_file_resumes_from_what_already_arrived() {
    let mut harness = harness(RICH);
    host_files(&mut harness);
    harness.feed(TransferEvent::ReceiveFiles(PathBuf::from("/in")));
    harness.feed(listed(&[], None));
    let actions = harness.feed(TransferEvent::Fetched {
        transfer_id: 40,
        index: 0,
        received: 60,
        complete: false,
    });
    assert_eq!(fetches(&actions), [(0, 60, PathBuf::from("/in/Report.pdf"))]);
    let stale = harness.feed(TransferEvent::Fetched {
        transfer_id: 40,
        index: 2,
        received: 1,
        complete: true,
    });
    assert_eq!(stale, []);
}

#[test]
fn a_file_that_keeps_failing_is_skipped_after_three_retries() {
    let mut harness = harness(RICH);
    host_files(&mut harness);
    harness.feed(TransferEvent::ReceiveFiles(PathBuf::from("/in")));
    harness.feed(listed(&[], None));
    let failed = || TransferEvent::Fetched {
        transfer_id: 40,
        index: 0,
        received: 0,
        complete: false,
    };
    for _ in 0..FETCH_ATTEMPTS {
        assert_eq!(fetches(&harness.feed(failed()))[0].0, 0);
    }
    assert_eq!(fetches(&harness.feed(failed()))[0].0, 2);
}

fn receiving_into(harness: &mut Harness<Transfers>, folder: &str) {
    host_files(harness);
    harness.feed(TransferEvent::ReceiveFiles(PathBuf::from(folder)));
    harness.feed(listed(&[], None));
}

fn fetched(received: u64) -> TransferEvent {
    TransferEvent::Fetched {
        transfer_id: 40,
        index: 0,
        received,
        complete: false,
    }
}

#[test]
fn a_fetch_cut_off_by_a_lost_link_waits_and_resumes_from_its_offset_on_the_next_link() {
    let mut harness = harness(RICH);
    receiving_into(&mut harness, "/in");
    harness.feed(TransferEvent::Disable);
    let parked = harness.feed(fetched(60));
    assert_eq!(fetches(&parked), []);
    assert!(
        parked
            .iter()
            .any(|action| matches!(action, TransferAction::Progress(progress) if progress.done_bytes == 60))
    );
    let resumed = harness.feed(TransferEvent::Enable(RICH));
    assert_eq!(fetches(&resumed), [(0, 60, PathBuf::from("/in/Report.pdf"))]);
}

#[test]
fn retries_spent_on_a_dying_link_do_not_count_against_the_next_link() {
    let mut harness = harness(RICH);
    receiving_into(&mut harness, "/in");
    assert_eq!(fetches(&harness.feed(fetched(60)))[0].1, 60);
    harness.feed(TransferEvent::Disable);
    assert_eq!(fetches(&harness.feed(fetched(60))), []);
    assert_eq!(fetches(&harness.feed(TransferEvent::Enable(RICH)))[0].1, 60);
    for _ in 0..FETCH_ATTEMPTS {
        assert_eq!(
            fetches(&harness.feed(fetched(60)))[0],
            (0, 60, PathBuf::from("/in/Report.pdf"))
        );
    }
    assert_eq!(fetches(&harness.feed(fetched(60)))[0].0, 2);
}

#[test]
fn dropped_files_are_offered_and_served_on_request() {
    let mut harness = harness(RICH);
    let paths = vec![PathBuf::from("/Users/alice/a.txt")];
    assert_eq!(
        harness.feed(TransferEvent::SendFiles(paths.clone())),
        [TransferAction::ScanFiles(paths)]
    );
    let file = LocalFile {
        path: PathBuf::from("/Users/alice/a.txt"),
        name: "a.txt".into(),
        size: 10,
        directory: false,
    };
    let actions = harness.feed(TransferEvent::Scanned(vec![file]));
    assert!(matches!(
        &actions[0],
        TransferAction::Control(wire::client_message::Msg::FileOffer(wire::FileOffer {
            files: Some(wire::FileList { transfer_id: 1, .. })
        }))
    ));
    let ask = |index, offset| TransferEvent::FileRequested {
        stream: 5,
        request: wire::FileRequest {
            transfer_id: 1,
            index,
            offset,
        },
    };
    assert_eq!(
        harness.feed(ask(0, 4)),
        [TransferAction::ServeFile {
            stream: 5,
            transfer_id: 1,
            path: PathBuf::from("/Users/alice/a.txt"),
            offset: 4
        }]
    );
    assert_eq!(
        harness.feed(ask(1, 0)),
        [TransferAction::RefuseFile { stream: 5 }]
    );
    assert_eq!(
        harness.feed(ask(0, 11)),
        [TransferAction::RefuseFile { stream: 5 }]
    );
    let progress = harness.feed(TransferEvent::Served {
        transfer_id: 1,
        bytes: 6,
    });
    assert!(matches!(
        &progress[..],
        [TransferAction::Progress(TransferProgress {
            done_bytes: 6,
            total_bytes: 10,
            ..
        })]
    ));
}

#[test]
fn a_refused_offer_shows_why() {
    let mut harness = harness(RICH);
    harness.feed(TransferEvent::Scanned(vec![LocalFile {
        path: PathBuf::from("/x/big.iso"),
        name: "big.iso".into(),
        size: 1 << 40,
        directory: false,
    }]));
    let actions = harness.feed(TransferEvent::OfferAnswered(wire::FileOfferAnswer {
        transfer_id: 1,
        accepted: false,
        refusal: wire::FileRefusal::NoSpace as i32,
    }));
    assert!(matches!(
        &actions[..],
        [TransferAction::Progress(TransferProgress {
            refusal: Some(wire::FileRefusal::NoSpace),
            ..
        })]
    ));
    assert_eq!(
        harness.feed(TransferEvent::FileRequested {
            stream: 1,
            request: wire::FileRequest {
                transfer_id: 1,
                index: 0,
                offset: 0
            }
        }),
        [TransferAction::RefuseFile { stream: 1 }]
    );
}

#[test]
fn ending_the_session_empties_waiting_pastes() {
    let mut harness = harness(RICH);
    harness.feed(TransferEvent::HostOffer(wire::ClipboardOffer {
        offer_id: 1,
        formats: to_wire(&[ClipboardFormat::Text]),
    }));
    harness.feed(TransferEvent::PasteNeeded {
        paste: 4,
        format: ClipboardFormat::Text,
    });
    assert_eq!(
        harness.feed(TransferEvent::Disable),
        [
            TransferAction::Watch(false),
            TransferAction::Deliver { paste: 4, data: None }
        ]
    );
}

#[test]
fn clipboard_bytes_round_trip_by_format() {
    for data in [
        ClipboardData::Text("héllo".into()),
        ClipboardData::Html("<p>x</p>".into()),
        ClipboardData::Png(Bytes::from_static(b"\x89PNG")),
    ] {
        let format = data.format();
        let bytes = encode_clipboard(data.clone()).unwrap();
        assert_eq!(decode_clipboard(format, bytes), Some(data));
    }
    assert_eq!(encode_clipboard(ClipboardData::Files(Vec::new())), None);
    assert_eq!(
        decode_clipboard(ClipboardFormat::Text, Bytes::from_static(&[0xff])),
        None
    );
}
