use std::time::Duration;

use openremote_testkit::{PathProfile, StreamCall};
use openremote_viewer::{Command, Phase};

use crate::clock::on_virtual_clock;
use crate::rig::{IPAD, Rig};
use crate::viewer::{Shown, Viewer, time_to_first_frame};

const PRECONNECTED_BUDGET: Duration = Duration::from_millis(300);
const COLD_BUDGET: Duration = Duration::from_millis(500);

pub(crate) fn tailnet_path() -> PathProfile {
    PathProfile {
        latency_us: 5_000,
        jitter_us: 500,
        ..PathProfile::IDEAL
    }
}

#[test]
fn a_viewer_connects_and_presents_the_first_keyframe_of_the_stream() {
    on_virtual_clock(async {
        let rig = Rig::start(1, tailnet_path()).await;
        let viewer = Viewer::start(&rig, IPAD);
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(10).await;
        assert_eq!(viewer.phases(), [Phase::Starting, Phase::Streaming]);
        let started = viewer.streams();
        assert_eq!(started.len(), 1);
        let epoch = u16::try_from(started[0].epoch).unwrap();
        let shown = viewer.shown();
        assert_eq!(
            shown[0],
            Shown {
                epoch,
                frame: 0,
                keyframe: true
            }
        );
        assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{shown:?}");
        assert!(
            rig.fakes
                .stream
                .calls()
                .iter()
                .any(|call| matches!(call, StreamCall::Start(request) if epoch == request.epoch))
        );
        rig.stop().await;
    });
}

#[test]
fn a_preconnected_viewer_shows_the_first_frame_within_300_ms_of_start() {
    on_virtual_clock(async {
        let rig = Rig::start(2, tailnet_path()).await;
        let viewer = Viewer::spawn(&rig, IPAD);
        viewer.command(Command::Preconnect);
        viewer.reached(&Phase::Ready).await;
        assert!(rig.fakes.stream.calls().contains(&StreamCall::Prepare(1)));
        viewer.command(Command::Start { view_only: false });
        let first = time_to_first_frame(&viewer).await;
        assert!(first <= PRECONNECTED_BUDGET, "first frame after {first:?}");
        assert_eq!(
            viewer.phases(),
            [
                Phase::Preconnecting,
                Phase::Ready,
                Phase::Starting,
                Phase::Streaming
            ]
        );
        rig.stop().await;
    });
}

#[test]
fn a_cold_start_shows_the_first_frame_within_500_ms() {
    on_virtual_clock(async {
        let rig = Rig::start(3, tailnet_path()).await;
        let viewer = Viewer::start(&rig, IPAD);
        let first = time_to_first_frame(&viewer).await;
        assert!(first <= COLD_BUDGET, "first frame after {first:?}");
        rig.stop().await;
    });
}
