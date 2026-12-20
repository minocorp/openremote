#[path = "../../../fuzz/harness/datagram_host.rs"]
mod datagram_host;
#[path = "../../../fuzz/harness/datagram_viewer.rs"]
mod datagram_viewer;
#[path = "../../../fuzz/harness/ipc_framing.rs"]
mod ipc_framing;
#[path = "../../../fuzz/harness/localapi_json.rs"]
mod localapi_json;
#[path = "../../../fuzz/harness/reassembly.rs"]
mod reassembly;
#[path = "../../../fuzz/harness/refine_tile.rs"]
mod refine_tile;
#[path = "../../../fuzz/harness/remote_dispatch.rs"]
mod remote_dispatch;
#[path = "../../../fuzz/harness/stream_frame.rs"]
mod stream_frame;

use std::fs;
use std::path::{Path, PathBuf};

fn harness(target: &str) -> Option<fn(&[u8])> {
    Some(match target {
        "datagram_host" => datagram_host::run,
        "datagram_viewer" => datagram_viewer::run,
        "stream_frame" => stream_frame::run,
        "reassembly" => reassembly::run,
        "ipc_framing" => ipc_framing::run,
        "remote_dispatch" => remote_dispatch::run,
        "localapi_json" => localapi_json::run,
        "refine_tile" => refine_tile::run,
        _ => return None,
    })
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
}

#[test]
fn every_saved_fuzz_crash_input_runs_clean_through_the_target_that_found_it() {
    let regressions = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fuzz/regressions");
    let mut replayed = 0;
    for folder in entries(&regressions) {
        let target = folder.file_name().unwrap().to_string_lossy().into_owned();
        let run = harness(&target).unwrap_or_else(|| panic!("no fuzz target is called {target}"));
        for input in entries(&folder) {
            run(&fs::read(&input).unwrap());
            replayed += 1;
        }
    }
    assert!(replayed > 0, "no saved inputs under {}", regressions.display());
}

#[test]
fn every_fuzz_target_has_a_harness_this_test_can_run() {
    let targets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fuzz/fuzz_targets");
    for source in entries(&targets) {
        let target = source.file_stem().unwrap().to_string_lossy().into_owned();
        assert!(harness(&target).is_some(), "{target}");
    }
}
