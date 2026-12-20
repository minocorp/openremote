use std::path::PathBuf;

use openremote_proto::wire::{FileEntry, FileList, FileRequest};

use super::*;

const LINK: ConnId = ConnId(1);
const NEXT_LINK: ConnId = ConnId(2);

fn folder() -> PathBuf {
    PathBuf::from("/downloads")
}

fn at(path: &str) -> PathBuf {
    path.split('/').fold(folder(), |path, part| path.join(part))
}

fn file(path: &str) -> FileEntry {
    FileEntry {
        path: path.to_owned(),
        size: 1_000,
        directory: false,
    }
}

fn directory(path: &str) -> FileEntry {
    FileEntry {
        path: path.to_owned(),
        size: 0,
        directory: true,
    }
}

fn accepted(transfer_id: u64, entries: Vec<FileEntry>) -> UploadEvent {
    UploadEvent::Accepted {
        files: FileList { transfer_id, entries },
        folder: folder(),
    }
}

fn listed(transfer_id: u64, names: &[&str]) -> UploadEvent {
    UploadEvent::Listed {
        transfer_id,
        names: names.iter().map(|name| (*name).to_owned()).collect(),
    }
}

fn fetch(conn: ConnId, transfer_id: u64, index: u32, offset: u64, path: &str) -> UploadOp {
    UploadOp::Fetch {
        conn,
        request: FileRequest {
            transfer_id,
            index,
            offset,
        },
        path: at(path),
    }
}

fn result(conn: ConnId, index: u32, received: u64, end: FetchEnd) -> UploadEvent {
    UploadEvent::Fetched(Fetched {
        conn,
        transfer_id: 1,
        index,
        received,
        end,
    })
}

const CUT: FetchEnd = FetchEnd::Broken { link_closed: false };
const LOST: FetchEnd = FetchEnd::Broken { link_closed: true };

fn feed(uploads: &mut Uploads, event: UploadEvent) -> Vec<UploadOp> {
    let mut out = Vec::new();
    uploads.handle(event, &mut out);
    out
}

fn uploading(entries: Vec<FileEntry>) -> Uploads {
    let mut uploads = Uploads::default();
    feed(&mut uploads, UploadEvent::Linked(Some(LINK)));
    feed(&mut uploads, accepted(1, entries));
    feed(&mut uploads, listed(1, &[]));
    uploads
}

#[test]
fn an_accepted_offer_first_lists_the_downloads_folder() {
    let mut uploads = Uploads::default();
    feed(&mut uploads, UploadEvent::Linked(Some(LINK)));
    assert_eq!(
        feed(&mut uploads, accepted(1, vec![file("a.txt")])),
        [UploadOp::List {
            transfer_id: 1,
            folder: folder()
        }]
    );
}

#[test]
fn the_listing_makes_folders_skips_unsafe_names_and_fetches_the_first_file_from_the_start() {
    let mut uploads = Uploads::default();
    feed(&mut uploads, UploadEvent::Linked(Some(LINK)));
    feed(
        &mut uploads,
        accepted(
            1,
            vec![file("../escape.txt"), directory("album"), file("album/a.png")],
        ),
    );
    assert_eq!(
        feed(&mut uploads, listed(1, &["Album"])),
        [
            UploadOp::MakeDir(at("album (2)")),
            fetch(LINK, 1, 2, 0, "album (2)/a.png")
        ]
    );
}

#[test]
fn a_completed_file_moves_on_and_the_last_one_lets_the_next_offer_list() {
    let mut uploads = uploading(vec![file("a.txt"), file("b.txt")]);
    assert_eq!(feed(&mut uploads, accepted(2, vec![file("c.txt")])), []);
    assert_eq!(
        feed(&mut uploads, result(LINK, 0, 1_000, FetchEnd::Complete)),
        [fetch(LINK, 1, 1, 0, "b.txt")]
    );
    assert_eq!(
        feed(&mut uploads, result(LINK, 1, 1_000, FetchEnd::Complete)),
        [UploadOp::List {
            transfer_id: 2,
            folder: folder()
        }]
    );
    assert_eq!(
        feed(&mut uploads, listed(2, &["a.txt", "b.txt"])),
        [fetch(LINK, 2, 0, 0, "c.txt")]
    );
}

#[test]
fn queued_bytes_count_the_files_not_yet_finished_across_every_waiting_offer() {
    let mut uploads = uploading(vec![file("a.txt"), directory("album"), file("album/b.txt")]);
    feed(&mut uploads, accepted(2, vec![file("c.txt"), file("../d.txt")]));
    assert_eq!(uploads.queued_bytes(), 3_000);
    feed(&mut uploads, result(LINK, 0, 1_000, FetchEnd::Complete));
    assert_eq!(uploads.queued_bytes(), 2_000);
    feed(&mut uploads, UploadEvent::Forget);
    assert_eq!(uploads.queued_bytes(), 0);
}

#[test]
fn an_offer_of_only_folders_finishes_once_they_are_made() {
    let mut uploads = Uploads::default();
    feed(&mut uploads, UploadEvent::Linked(Some(LINK)));
    feed(&mut uploads, accepted(1, vec![directory("empty")]));
    feed(&mut uploads, accepted(2, vec![file("next.txt")]));
    assert_eq!(
        feed(&mut uploads, listed(1, &[])),
        [
            UploadOp::MakeDir(at("empty")),
            UploadOp::List {
                transfer_id: 2,
                folder: folder()
            }
        ]
    );
}

#[test]
fn a_fetch_cut_on_a_live_link_retries_from_its_offset_three_times_then_gives_up() {
    let mut uploads = uploading(vec![file("a.txt"), file("b.txt")]);
    assert_eq!(
        feed(&mut uploads, result(LINK, 0, 100, CUT)),
        [fetch(LINK, 1, 0, 100, "a.txt")]
    );
    assert_eq!(
        feed(&mut uploads, result(LINK, 0, 200, CUT)),
        [fetch(LINK, 1, 0, 200, "a.txt")]
    );
    assert_eq!(
        feed(&mut uploads, result(LINK, 0, 250, CUT)),
        [UploadOp::Discard(at("a.txt")), fetch(LINK, 1, 1, 0, "b.txt")]
    );
}

#[test]
fn a_file_the_viewer_refuses_is_discarded_and_skipped() {
    let mut uploads = uploading(vec![file("a.txt"), file("b.txt")]);
    assert_eq!(
        feed(&mut uploads, result(LINK, 0, 0, FetchEnd::Refused)),
        [UploadOp::Discard(at("a.txt")), fetch(LINK, 1, 1, 0, "b.txt")]
    );
}

#[test]
fn a_lost_link_pauses_the_file_at_its_offset_until_a_new_link_arrives() {
    for lost_before_unlinked in [false, true] {
        let mut uploads = uploading(vec![file("a.txt")]);
        if lost_before_unlinked {
            assert_eq!(feed(&mut uploads, result(LINK, 0, 500, LOST)), []);
        }
        assert_eq!(feed(&mut uploads, UploadEvent::Linked(None)), []);
        if !lost_before_unlinked {
            assert_eq!(feed(&mut uploads, result(LINK, 0, 500, LOST)), []);
        }
        assert_eq!(
            feed(&mut uploads, UploadEvent::Linked(Some(NEXT_LINK))),
            [fetch(NEXT_LINK, 1, 0, 500, "a.txt")]
        );
    }
}

#[test]
fn a_cut_after_the_link_dropped_waits_instead_of_spending_retries() {
    let mut uploads = uploading(vec![file("a.txt")]);
    feed(&mut uploads, UploadEvent::Linked(None));
    assert_eq!(feed(&mut uploads, result(LINK, 0, 300, CUT)), []);
    assert_eq!(
        feed(&mut uploads, UploadEvent::Linked(Some(NEXT_LINK))),
        [fetch(NEXT_LINK, 1, 0, 300, "a.txt")]
    );
}

#[test]
fn a_dropped_link_gives_the_file_a_fresh_retry_budget() {
    let mut uploads = uploading(vec![file("a.txt")]);
    feed(&mut uploads, result(LINK, 0, 100, CUT));
    feed(&mut uploads, result(LINK, 0, 200, CUT));
    feed(&mut uploads, UploadEvent::Linked(None));
    feed(&mut uploads, result(LINK, 0, 300, LOST));
    feed(&mut uploads, UploadEvent::Linked(Some(NEXT_LINK)));
    assert_eq!(
        feed(&mut uploads, result(NEXT_LINK, 0, 400, CUT)),
        [fetch(NEXT_LINK, 1, 0, 400, "a.txt")]
    );
    assert_eq!(
        feed(&mut uploads, result(NEXT_LINK, 0, 500, CUT)),
        [fetch(NEXT_LINK, 1, 0, 500, "a.txt")]
    );
    assert_eq!(
        feed(&mut uploads, result(NEXT_LINK, 0, 600, CUT)),
        [UploadOp::Discard(at("a.txt"))]
    );
}

#[test]
fn a_result_from_the_old_link_after_a_resume_continues_on_the_new_link() {
    let mut uploads = uploading(vec![file("a.txt")]);
    feed(&mut uploads, UploadEvent::Linked(None));
    assert_eq!(feed(&mut uploads, UploadEvent::Linked(Some(NEXT_LINK))), []);
    assert_eq!(
        feed(&mut uploads, result(LINK, 0, 700, LOST)),
        [fetch(NEXT_LINK, 1, 0, 700, "a.txt")]
    );
}

#[test]
fn an_offer_accepted_without_a_link_waits_for_one() {
    let mut uploads = Uploads::default();
    feed(&mut uploads, accepted(1, vec![file("a.txt")]));
    assert_eq!(feed(&mut uploads, listed(1, &[])), []);
    assert_eq!(
        feed(&mut uploads, UploadEvent::Linked(Some(LINK))),
        [fetch(LINK, 1, 0, 0, "a.txt")]
    );
}

#[test]
fn results_that_do_not_match_the_running_fetch_are_ignored() {
    let mut uploads = uploading(vec![file("a.txt"), file("b.txt")]);
    let strays = [
        result(NEXT_LINK, 0, 1_000, FetchEnd::Complete),
        result(LINK, 1, 1_000, FetchEnd::Complete),
        UploadEvent::Fetched(Fetched {
            conn: LINK,
            transfer_id: 9,
            index: 0,
            received: 1_000,
            end: FetchEnd::Complete,
        }),
        listed(1, &[]),
    ];
    for stray in strays {
        assert_eq!(feed(&mut uploads, stray), []);
    }
}

#[test]
fn forgetting_discards_only_the_file_in_progress_and_ignores_late_results() {
    let mut uploads = uploading(vec![file("a.txt"), file("b.txt")]);
    feed(&mut uploads, result(LINK, 0, 1_000, FetchEnd::Complete));
    assert_eq!(
        feed(&mut uploads, UploadEvent::Forget),
        [UploadOp::Discard(at("b.txt"))]
    );
    assert_eq!(feed(&mut uploads, result(LINK, 1, 400, LOST)), []);
    assert_eq!(feed(&mut uploads, listed(1, &[])), []);
}

#[test]
fn forgetting_a_paused_file_discards_it_and_forgetting_before_the_listing_discards_nothing() {
    let mut paused = uploading(vec![file("a.txt")]);
    feed(&mut paused, UploadEvent::Linked(None));
    feed(&mut paused, result(LINK, 0, 500, LOST));
    assert_eq!(
        feed(&mut paused, UploadEvent::Forget),
        [UploadOp::Discard(at("a.txt"))]
    );
    let mut unlisted = Uploads::default();
    feed(&mut unlisted, UploadEvent::Linked(Some(LINK)));
    feed(&mut unlisted, accepted(1, vec![file("a.txt")]));
    assert_eq!(feed(&mut unlisted, UploadEvent::Forget), []);
}

#[test]
fn a_forgotten_link_is_not_used_by_the_next_offer() {
    let mut uploads = uploading(vec![file("a.txt")]);
    feed(&mut uploads, UploadEvent::Forget);
    feed(&mut uploads, accepted(1, vec![file("b.txt")]));
    assert_eq!(feed(&mut uploads, listed(1, &[])), []);
    assert_eq!(
        feed(&mut uploads, UploadEvent::Linked(Some(NEXT_LINK))),
        [fetch(NEXT_LINK, 1, 0, 0, "b.txt")]
    );
}
