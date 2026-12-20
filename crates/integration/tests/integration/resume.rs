use std::time::Duration;

use openremote_testkit::{PathProfile, SystemCall};
use openremote_viewer::{EndCause, Phase, Problem, Update};

use crate::clock::{on_virtual_clock, pass};
use crate::connect::tailnet_path;
use crate::rig::{IPAD, Rig};
use crate::viewer::{Shown, Viewer};

const OUTAGE: Duration = Duration::from_secs(12);
const RESUME_WINDOW: Duration = Duration::from_secs(30);
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
const NOTICED: Duration = Duration::from_secs(12);

fn cut() -> PathProfile {
    PathProfile {
        loss: 1.0,
        ..tailnet_path()
    }
}

fn resumed_welcomes(viewer: &Viewer) -> Vec<bool> {
    viewer
        .updates()
        .into_iter()
        .filter_map(|(_, update)| match update {
            Update::Welcome(welcome) => Some(welcome.resumed),
            _ => None,
        })
        .collect()
}

#[test]
fn a_path_that_comes_back_within_30_s_resumes_the_same_session_on_a_new_epoch() {
    on_virtual_clock(async {
        let rig = Rig::start(30, tailnet_path()).await;
        let viewer = Viewer::start(&rig, IPAD);
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(10).await;

        rig.pair.switch_path(cut());
        let noticed = viewer.reached_within(NOTICED, &Phase::Reconnecting).await;
        assert!(noticed >= IDLE_TIMEOUT, "{noticed:?}");
        pass(OUTAGE.saturating_sub(noticed)).await;
        rig.pair.switch_path(tailnet_path());
        viewer.reached(&Phase::Streaming).await;
        let before = viewer.shown().len();
        viewer.shows_frames(before + 10).await;

        assert_eq!(
            viewer.phases(),
            [
                Phase::Starting,
                Phase::Streaming,
                Phase::Reconnecting,
                Phase::Streaming
            ]
        );
        assert_eq!(resumed_welcomes(&viewer), [false, true]);
        let epochs: Vec<u32> = viewer.streams().iter().map(|started| started.epoch).collect();
        assert_eq!(epochs.len(), 2, "{epochs:?}");
        assert!(epochs[1] > epochs[0]);
        let shown = viewer.shown();
        assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{shown:?}");
        let new_epoch = u16::try_from(epochs[1]).unwrap();
        let first_after = shown.iter().find(|frame| frame.epoch == new_epoch).copied();
        assert_eq!(
            first_after,
            Some(Shown {
                epoch: new_epoch,
                frame: 0,
                keyframe: true
            })
        );
        let session = rig.status().current.expect("the session lives on");
        assert!(u128::from(session.elapsed_ms) >= OUTAGE.as_millis());
        let system = rig.fakes.system.calls();
        assert!(!system.contains(&SystemCall::HoldAwake(false)), "{system:?}");
        assert!(!system.contains(&SystemCall::SetIndicator(None)), "{system:?}");
        rig.stop().await;
    });
}

#[test]
fn a_path_that_stays_down_ends_the_session_after_the_30_s_resume_window() {
    on_virtual_clock(async {
        let rig = Rig::start(31, tailnet_path()).await;
        let viewer = Viewer::start(&rig, IPAD);
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(5).await;

        rig.pair.switch_path(cut());
        viewer.reached_within(NOTICED, &Phase::Reconnecting).await;
        let lost = Phase::Ended(EndCause::Problem(Problem::ConnectionLost));
        pass(RESUME_WINDOW.saturating_sub(Duration::from_secs(1))).await;
        assert_eq!(viewer.phase(), Some(Phase::Reconnecting));
        viewer.reached(&lost).await;
        assert_eq!(
            viewer.phases(),
            [Phase::Starting, Phase::Streaming, Phase::Reconnecting, lost]
        );
        pass(IDLE_TIMEOUT).await;
        assert_eq!(rig.status().current, None);
        let system = rig.fakes.system.calls();
        assert!(system.contains(&SystemCall::HoldAwake(false)), "{system:?}");
        assert!(system.contains(&SystemCall::SetIndicator(None)), "{system:?}");
        rig.stop().await;
    });
}
