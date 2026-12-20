use std::time::Duration;

use openremote_testkit::PathProfile;
use openremote_viewer::{LatencySplit, Phase};

use crate::clock::{on_virtual_clock, pass};
use crate::rig::{IPAD, Rig};
use crate::viewer::{VIEWER_CLOCK_START_US, Viewer};

const ONE_WAY_US: u64 = 20_000;
const SETTLE: Duration = Duration::from_secs(3);
const HOST_BUDGET_US: u64 = 5_000;
const NETWORK_SLACK_US: u64 = 15_000;

#[test]
fn the_latency_split_is_plausible_when_host_and_viewer_clocks_start_far_apart() {
    on_virtual_clock(async {
        let path = PathProfile {
            latency_us: ONE_WAY_US,
            jitter_us: 1_000,
            ..PathProfile::IDEAL
        };
        let rig = Rig::start(80, path).await;
        let viewer = Viewer::start(&rig, IPAD);
        viewer.reached(&Phase::Streaming).await;
        pass(SETTLE).await;
        let samples = viewer.handle.stats();
        assert!(samples.iter().all(|sample| sample.at_us >= VIEWER_CLOCK_START_US));
        let splits: Vec<LatencySplit> = samples.iter().filter_map(|sample| sample.latency).collect();
        let settled = splits
            .last()
            .expect("latency is measured once time sync has a sample");
        assert!(
            splits
                .iter()
                .all(|split| split.network_us > 0 && split.host_us <= HOST_BUDGET_US),
            "{splits:?}"
        );
        assert!(
            (ONE_WAY_US..=ONE_WAY_US + NETWORK_SLACK_US).contains(&settled.network_us),
            "{splits:?}"
        );
        rig.stop().await;
    });
}
