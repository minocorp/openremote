use std::sync::Arc;
use std::time::Duration;

use openremote_testkit::{FakeStream, PathProfile, RateLimit, StreamCall};
use parking_lot::Mutex;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::clock::{on_virtual_clock, pass};
use crate::rig::{IPAD, Rig};
use crate::viewer::{Shown, Viewer};

const KEYFRAME_SPACING: Duration = Duration::from_millis(50);
const OUTAGES: usize = 5;
const OUTAGE: Duration = Duration::from_millis(250);

struct KeyframeLog {
    at: Arc<Mutex<Vec<Instant>>>,
    watcher: JoinHandle<()>,
}

impl KeyframeLog {
    fn watch(stream: FakeStream) -> Self {
        let at = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&at);
        let watcher = tokio::spawn(async move {
            let mut seen = 0;
            loop {
                tokio::time::sleep(Duration::from_millis(1)).await;
                let requests = stream
                    .calls()
                    .iter()
                    .filter(|call| matches!(call, StreamCall::RequestKeyframe))
                    .count();
                log.lock().extend((seen..requests).map(|_| Instant::now()));
                seen = requests;
            }
        });
        Self { at, watcher }
    }

    fn requests(&self) -> Vec<Instant> {
        self.at.lock().clone()
    }
}

impl Drop for KeyframeLog {
    fn drop(&mut self) {
        self.watcher.abort();
    }
}

fn assert_in_order(shown: &[Shown]) {
    assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{shown:?}");
}

fn assert_keyframes_bounded(log: &KeyframeLog, over: Duration) {
    let requests = log.requests();
    let bound = usize::try_from(over.as_millis() / KEYFRAME_SPACING.as_millis()).unwrap() + 1;
    assert!(
        requests.len() <= bound,
        "{} keyframe requests in {over:?}",
        requests.len()
    );
    for pair in requests.windows(2) {
        assert!(
            pair[1] - pair[0] >= KEYFRAME_SPACING,
            "two keyframes {:?} apart",
            pair[1] - pair[0]
        );
    }
}

async fn stream_through(seed: u64, path: PathProfile, run: Duration) -> (Rig, Viewer, KeyframeLog) {
    let rig = Rig::start(seed, path).await;
    let keyframes = KeyframeLog::watch(rig.fakes.stream.clone());
    let viewer = Viewer::start(&rig, IPAD);
    viewer.reached(&openremote_viewer::Phase::Streaming).await;
    pass(run).await;
    (rig, viewer, keyframes)
}

#[test]
fn a_lossy_path_with_short_outages_shows_frames_strictly_in_order_with_bounded_keyframe_requests() {
    on_virtual_clock(async {
        let lossy = PathProfile {
            latency_us: 20_000,
            jitter_us: 3_000,
            loss: 0.02,
            ..PathProfile::IDEAL
        };
        let blackout = PathProfile { loss: 1.0, ..lossy };
        let started = Instant::now();
        let (rig, viewer, keyframes) = stream_through(70, lossy, Duration::from_secs(1)).await;
        for _ in 0..OUTAGES {
            rig.pair.switch_path(blackout);
            pass(OUTAGE).await;
            rig.pair.switch_path(lossy);
            pass(Duration::from_millis(700)).await;
        }
        let before = viewer.shown().len();
        viewer.shows_frames(before + 30).await;
        let shown = viewer.shown();
        assert_in_order(&shown);
        assert!(rig.pair.host_to_viewer().lost > 0);
        assert!(!keyframes.requests().is_empty(), "no outage ever cost a keyframe");
        assert_keyframes_bounded(&keyframes, started.elapsed());
        drop(keyframes);
        rig.stop().await;
    });
}

#[test]
fn a_reordering_path_still_shows_frames_strictly_in_order_with_bounded_keyframe_requests() {
    on_virtual_clock(async {
        let reordering = PathProfile {
            latency_us: 10_000,
            jitter_us: 4_000,
            reorder: 0.1,
            reorder_delay_us: 15_000,
            ..PathProfile::IDEAL
        };
        let run = Duration::from_secs(5);
        let (rig, viewer, keyframes) = stream_through(71, reordering, run).await;
        let shown = viewer.shown();
        assert_in_order(&shown);
        assert!(shown.len() > 200, "only {} frames in {run:?}", shown.len());
        assert_keyframes_bounded(&keyframes, run);
        drop(keyframes);
        rig.stop().await;
    });
}

fn bitrates(stream: &FakeStream) -> Vec<u32> {
    stream
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            StreamCall::SetBitrate(bps) => Some(bps),
            _ => None,
        })
        .collect()
}

#[test]
fn the_bitrate_falls_when_bandwidth_drops_and_climbs_again_when_it_returns() {
    on_virtual_clock(async {
        let open = PathProfile {
            latency_us: 10_000,
            ..PathProfile::IDEAL
        };
        let narrow = PathProfile {
            rate: Some(RateLimit {
                bits_per_second: 3_000_000,
                burst_bytes: 16 * 1024,
                queue_bytes: 64 * 1024,
            }),
            ..open
        };
        let (rig, viewer, keyframes) = stream_through(72, open, Duration::from_secs(3)).await;
        let before = bitrates(&rig.fakes.stream).len();
        rig.pair.switch_path(narrow);
        pass(Duration::from_secs(8)).await;
        let during = bitrates(&rig.fakes.stream).split_off(before);
        let lowest = *during.iter().min().expect("the bitrate was lowered");
        assert!(
            lowest <= 3_000_000,
            "never went below {lowest} bps on a 3 Mbps path: {during:?}"
        );
        let narrowed = bitrates(&rig.fakes.stream).len();
        rig.pair.switch_path(open);
        pass(Duration::from_secs(15)).await;
        let after = bitrates(&rig.fakes.stream).split_off(narrowed);
        let highest = after.iter().copied().max().unwrap_or(lowest);
        assert!(
            highest >= lowest * 2,
            "stayed near {lowest} bps after the path opened: {after:?}"
        );
        assert_in_order(&viewer.shown());
        drop(keyframes);
        rig.stop().await;
    });
}
