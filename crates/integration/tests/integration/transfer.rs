use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use openremote_media::{CallError, ClipboardData, ClipboardFormat, Clock, HandBack};
use openremote_proto::wire::FileRefusal;
use openremote_testkit::{ClipboardCall, FakeClipboard, PathProfile, RateLimit};
use openremote_viewer::{Command, EndCause, Phase, Problem, TransferProgress, Update};

use crate::clock::{eventually, on_virtual_clock, pass};
use crate::connect::tailnet_path;
use crate::rig::{Fakes, IPAD, Rig};
use crate::viewer::{Options, PATIENCE, Viewer};

const FILE_LEN: usize = 3 * 1024 * 1024;

struct Paste {
    thread: JoinHandle<Result<ClipboardData, CallError>>,
    answered: HandBack,
}

fn paste_on_a_thread(clipboard: &FakeClipboard, clock: &Clock) -> Paste {
    let asked = clock.next_hand_back();
    let clipboard = clipboard.clone();
    let thread_clock = clock.clone();
    let thread = thread::spawn(move || {
        let pasted = clipboard.paste(ClipboardFormat::Text);
        thread_clock.hand_back();
        pasted
    });
    asked.wait();
    Paste {
        thread,
        answered: clock.next_hand_back(),
    }
}

async fn pasted(paste: Paste) -> Result<ClipboardData, CallError> {
    eventually(PATIENCE, "the paste is answered", || paste.answered.arrived()).await;
    paste.thread.join().unwrap()
}

async fn streaming(rig: &Rig) -> Viewer {
    let viewer = Viewer::start(rig, IPAD);
    viewer.reached(&Phase::Streaming).await;
    viewer.shows_frames(1).await;
    viewer
}

#[test]
fn text_copied_on_the_viewer_is_pulled_by_the_host_only_when_pasted() {
    on_virtual_clock(async {
        let rig = Rig::start(80, tailnet_path()).await;
        let viewer = streaming(&rig).await;
        eventually(PATIENCE, "the viewer watches its clipboard", || {
            viewer.clipboard.calls().contains(&ClipboardCall::Watch)
        })
        .await;
        viewer
            .clipboard
            .copy(vec![ClipboardData::Text("from the iPad".to_owned())]);
        eventually(PATIENCE, "the host promises the text", || {
            rig.fakes.clipboard.promised() == [ClipboardFormat::Text]
        })
        .await;
        assert_eq!(rig.fakes.clipboard.contents(), []);
        let paste = paste_on_a_thread(&rig.fakes.clipboard, &rig.clock);
        assert_eq!(
            pasted(paste).await,
            Ok(ClipboardData::Text("from the iPad".to_owned()))
        );
        rig.stop().await;
    });
}

#[test]
fn text_pasted_into_the_session_reaches_the_host_through_the_same_pull() {
    on_virtual_clock(async {
        let rig = Rig::start(81, tailnet_path()).await;
        let viewer = streaming(&rig).await;
        viewer.command(Command::PasteToRemote(vec![ClipboardData::Text(
            "pasted by hand".to_owned(),
        )]));
        eventually(PATIENCE, "the host promises the text", || {
            rig.fakes.clipboard.promised() == [ClipboardFormat::Text]
        })
        .await;
        let paste = paste_on_a_thread(&rig.fakes.clipboard, &rig.clock);
        assert_eq!(
            pasted(paste).await,
            Ok(ClipboardData::Text("pasted by hand".to_owned()))
        );
        rig.stop().await;
    });
}

#[test]
fn text_copied_on_the_host_is_pulled_by_the_viewer_only_when_pasted() {
    on_virtual_clock(async {
        let rig = Rig::start(82, tailnet_path()).await;
        let viewer = streaming(&rig).await;
        eventually(PATIENCE, "the host watches its clipboard", || {
            rig.fakes.clipboard.calls().contains(&ClipboardCall::Watch)
        })
        .await;
        rig.fakes
            .clipboard
            .copy(vec![ClipboardData::Text("from the Mac".to_owned())]);
        eventually(PATIENCE, "the viewer promises the text", || {
            viewer.clipboard.promised() == [ClipboardFormat::Text]
        })
        .await;
        let reads_before = rig
            .fakes
            .clipboard
            .calls()
            .iter()
            .filter(|call| matches!(call, ClipboardCall::Read(_)))
            .count();
        assert_eq!(reads_before, 0);
        let paste = paste_on_a_thread(&viewer.clipboard, &viewer.clock);
        assert_eq!(
            pasted(paste).await,
            Ok(ClipboardData::Text("from the Mac".to_owned()))
        );
        assert!(
            rig.fakes
                .clipboard
                .calls()
                .contains(&ClipboardCall::Read(ClipboardFormat::Text))
        );
        rig.stop().await;
    });
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from((index * 7 + index / 251) % 251).unwrap())
        .collect()
}

fn incoming_progress(viewer: &Viewer) -> Vec<TransferProgress> {
    viewer
        .updates()
        .into_iter()
        .filter_map(|(_, update)| match update {
            Update::Transfer(progress) if progress.incoming => Some(progress),
            _ => None,
        })
        .collect()
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |metadata| metadata.len())
}

fn narrow() -> PathProfile {
    PathProfile {
        rate: Some(RateLimit {
            bits_per_second: 8_000_000,
            burst_bytes: 16 * 1024,
            queue_bytes: 128 * 1024,
        }),
        ..tailnet_path()
    }
}

#[test]
fn a_file_copied_on_the_host_survives_a_dropped_path_and_resumes_from_its_offset() {
    on_virtual_clock(async {
        let rig = Rig::start(83, narrow()).await;
        let viewer = streaming(&rig).await;
        rig.fakes.stream.set_still(true);
        eventually(PATIENCE, "the host watches its clipboard", || {
            rig.fakes.clipboard.calls().contains(&ClipboardCall::Watch)
        })
        .await;
        let source_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path().join("report.bin");
        let original = pattern(FILE_LEN);
        std::fs::write(&source, &original).unwrap();
        rig.fakes
            .clipboard
            .copy(vec![ClipboardData::Files(vec![source.clone()])]);
        eventually(PATIENCE, "the viewer hears about the file", || {
            viewer
                .updates()
                .iter()
                .any(|(_, update)| matches!(update, Update::IncomingFiles(entries) if entries.len() == 1))
        })
        .await;
        let folder = tempfile::tempdir().unwrap();
        let dest: PathBuf = folder.path().join("report.bin");
        viewer.command(Command::ReceiveFiles(folder.path().to_path_buf()));
        eventually(PATIENCE, "a quarter of the file arrives", || {
            file_len(&dest) > u64::try_from(FILE_LEN / 4).unwrap()
        })
        .await;
        assert!(file_len(&dest) < u64::try_from(FILE_LEN).unwrap());

        rig.pair.switch_path(PathProfile {
            loss: 1.0,
            ..narrow()
        });
        viewer
            .reached_within(Duration::from_secs(12), &Phase::Reconnecting)
            .await;
        let flipped: Vec<u8> = original.iter().map(|byte| !byte).collect();
        std::fs::write(&source, &flipped).unwrap();
        pass(Duration::from_secs(2)).await;
        rig.pair.switch_path(narrow());
        viewer.reached(&Phase::Streaming).await;
        eventually(Duration::from_secs(20), "the transfer finishes", || {
            incoming_progress(&viewer)
                .last()
                .is_some_and(|progress| progress.done_bytes == u64::try_from(FILE_LEN).unwrap())
        })
        .await;

        let progress = incoming_progress(&viewer);
        let offset = usize::try_from(progress[0].done_bytes).unwrap();
        assert!(offset > 0 && offset < FILE_LEN, "{progress:?}");
        let received = std::fs::read(&dest).unwrap();
        assert_eq!(received.len(), FILE_LEN);
        assert!(
            received[..offset] == original[..offset],
            "the first part was fetched again"
        );
        assert!(
            received[offset..] == flipped[offset..],
            "the rest did not come from the offset"
        );
        rig.stop().await;
    });
}

fn cut() -> PathProfile {
    PathProfile {
        loss: 1.0,
        ..narrow()
    }
}

fn downloads_entries(rig: &Rig) -> usize {
    std::fs::read_dir(rig.downloads.path()).unwrap().count()
}

async fn sending_a_large_file(rig: &Rig, viewer: &Viewer, source: &Path) -> (Vec<u8>, PathBuf) {
    rig.fakes.stream.set_still(true);
    let original = pattern(FILE_LEN);
    std::fs::write(source, &original).unwrap();
    viewer.command(Command::SendFiles(vec![source.to_path_buf()]));
    let landed = rig.downloads.path().join(source.file_name().unwrap());
    eventually(PATIENCE, "a quarter of the file reaches the host", || {
        file_len(&landed) > u64::try_from(FILE_LEN / 4).unwrap()
    })
    .await;
    assert!(file_len(&landed) < u64::try_from(FILE_LEN).unwrap());
    (original, landed)
}

#[test]
fn a_file_sent_from_the_viewer_survives_a_dropped_path_and_continues_from_its_offset() {
    on_virtual_clock(async {
        let rig = Rig::start(85, narrow()).await;
        let viewer = streaming(&rig).await;
        let source_dir = tempfile::tempdir().unwrap();
        let (original, landed) =
            sending_a_large_file(&rig, &viewer, &source_dir.path().join("upload.bin")).await;

        rig.pair.switch_path(cut());
        viewer
            .reached_within(Duration::from_secs(12), &Phase::Reconnecting)
            .await;
        pass(Duration::from_secs(2)).await;
        let mut longest = file_len(&landed);
        rig.pair.switch_path(narrow());
        eventually(Duration::from_secs(20), "the host stores the whole file", || {
            let len = file_len(&landed);
            assert!(len >= longest, "the host started the file over");
            longest = len;
            len == u64::try_from(FILE_LEN).unwrap()
        })
        .await;
        pass(Duration::from_millis(100)).await;

        assert_eq!(
            viewer.phases(),
            [
                Phase::Starting,
                Phase::Streaming,
                Phase::Reconnecting,
                Phase::Streaming
            ]
        );
        assert!(std::fs::read(&landed).unwrap() == original);
        assert_eq!(downloads_entries(&rig), 1);
        rig.stop().await;
    });
}

#[test]
fn a_fresh_session_after_the_resume_window_does_not_continue_the_upload_or_keep_its_partial_file() {
    on_virtual_clock(async {
        let rig = Rig::start(86, narrow()).await;
        let viewer = streaming(&rig).await;
        let source_dir = tempfile::tempdir().unwrap();
        let (_, landed) = sending_a_large_file(&rig, &viewer, &source_dir.path().join("upload.bin")).await;

        rig.pair.switch_path(cut());
        let lost = Phase::Ended(EndCause::Problem(Problem::ConnectionLost));
        viewer.reached_within(Duration::from_secs(45), &lost).await;
        eventually(Duration::from_secs(15), "the host ends the session", || {
            rig.status().current.is_none()
        })
        .await;
        eventually(PATIENCE, "the partial file is removed", || !landed.exists()).await;

        rig.pair.switch_path(narrow());
        viewer.command(Command::Start { view_only: false });
        viewer.reached(&Phase::Streaming).await;
        pass(Duration::from_secs(5)).await;
        assert_eq!(downloads_entries(&rig), 0);
        rig.stop().await;
    });
}

#[test]
fn a_file_sent_from_the_viewer_lands_in_the_host_downloads_folder() {
    on_virtual_clock(async {
        let rig = Rig::start(84, tailnet_path()).await;
        let viewer = streaming(&rig).await;
        let source_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path().join("notes.txt");
        let content = pattern(200_000);
        std::fs::write(&source, &content).unwrap();
        viewer.command(Command::SendFiles(vec![source]));
        let landed = rig.downloads.path().join("notes.txt");
        eventually(PATIENCE, "the host stores the file", || {
            file_len(&landed) == u64::try_from(content.len()).unwrap()
        })
        .await;
        pass(Duration::from_millis(100)).await;
        assert!(std::fs::read(&landed).unwrap() == content);
        rig.stop().await;
    });
}

fn outgoing_progress(viewer: &Viewer) -> Vec<TransferProgress> {
    viewer
        .updates()
        .into_iter()
        .filter_map(|(_, update)| match update {
            Update::Transfer(progress) if !progress.incoming => Some(progress),
            _ => None,
        })
        .collect()
}

#[test]
fn a_file_larger_than_the_free_space_of_the_host_downloads_folder_is_refused_for_space() {
    on_virtual_clock(async {
        let fakes = Fakes {
            free_bytes: Some(100_000),
            ..Fakes::default()
        };
        let rig = Rig::start_with(85, tailnet_path(), fakes).await;
        let viewer = streaming(&rig).await;
        let source_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path().join("notes.txt");
        std::fs::write(&source, pattern(200_000)).unwrap();
        viewer.command(Command::SendFiles(vec![source]));
        eventually(PATIENCE, "the viewer shows why the host refused", || {
            outgoing_progress(&viewer)
                .last()
                .is_some_and(|progress| progress.refusal == Some(FileRefusal::NoSpace))
        })
        .await;
        pass(Duration::from_secs(1)).await;
        assert_eq!(downloads_entries(&rig), 0);
        rig.stop().await;
    });
}

#[test]
fn a_host_file_larger_than_the_free_space_of_the_chosen_folder_is_refused_for_space_on_the_viewer() {
    on_virtual_clock(async {
        let rig = Rig::start(86, tailnet_path()).await;
        let options = Options {
            free_bytes: Some(1_000),
            ..Options::default()
        };
        let viewer = Viewer::spawn_with(&rig, IPAD, options);
        viewer.command(Command::Start { view_only: false });
        viewer.reached(&Phase::Streaming).await;
        eventually(PATIENCE, "the host watches its clipboard", || {
            rig.fakes.clipboard.calls().contains(&ClipboardCall::Watch)
        })
        .await;
        let source_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path().join("report.bin");
        std::fs::write(&source, pattern(2_000)).unwrap();
        rig.fakes.clipboard.copy(vec![ClipboardData::Files(vec![source])]);
        eventually(PATIENCE, "the viewer hears about the file", || {
            viewer
                .updates()
                .iter()
                .any(|(_, update)| matches!(update, Update::IncomingFiles(entries) if entries.len() == 1))
        })
        .await;
        let folder = tempfile::tempdir().unwrap();
        viewer.command(Command::ReceiveFiles(folder.path().to_path_buf()));
        eventually(PATIENCE, "the viewer refuses for space", || {
            incoming_progress(&viewer)
                .last()
                .is_some_and(|progress| progress.refusal == Some(FileRefusal::NoSpace))
        })
        .await;
        pass(Duration::from_secs(1)).await;
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        rig.stop().await;
    });
}
