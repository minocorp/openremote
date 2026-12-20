use openremote_media::CallError;
use openremote_testkit::{StreamCall, SystemCall};
use openremote_viewer::{EndCause, Phase, Problem};

use crate::clock::{eventually, on_virtual_clock};
use crate::connect::tailnet_path;
use crate::rig::{IPAD, Rig};
use crate::viewer::{PATIENCE, Viewer};

fn keyframe_requests(rig: &Rig) -> usize {
    rig.fakes
        .stream
        .calls()
        .iter()
        .filter(|call| matches!(call, StreamCall::RequestKeyframe))
        .count()
}

#[test]
fn a_presenter_that_lost_its_decoder_gets_one_fresh_keyframe_and_no_frame_it_could_not_decode() {
    on_virtual_clock(async {
        let rig = Rig::start(90, tailnet_path()).await;
        let viewer = Viewer::start(&rig, IPAD);
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(10).await;
        let asked = keyframe_requests(&rig);
        viewer.presenter().expect("a presenter").request_keyframe();
        eventually(PATIENCE, "a fresh keyframe is shown", || {
            viewer
                .shown()
                .iter()
                .any(|shown| shown.keyframe && shown.frame > 0)
        })
        .await;
        assert_eq!(keyframe_requests(&rig), asked + 1);
        let shown = viewer.shown();
        for pair in shown.windows(2) {
            assert!(
                pair[1].frame == pair[0].frame + 1 || pair[1].keyframe,
                "{shown:?}"
            );
        }
        rig.stop().await;
    });
}

#[test]
fn a_presenter_that_fails_while_streaming_ends_the_session_with_no_usable_codec() {
    on_virtual_clock(async {
        let rig = Rig::start(91, tailnet_path()).await;
        let viewer = Viewer::start(&rig, IPAD);
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(3).await;
        viewer
            .presenter()
            .expect("a presenter")
            .fail(CallError::Unsupported);
        viewer
            .reached(&Phase::Ended(EndCause::Problem(Problem::NoUsableCodec)))
            .await;
        eventually(PATIENCE, "the host ends the session the viewer left", || {
            rig.fakes.system.calls().contains(&SystemCall::SetIndicator(None))
        })
        .await;
        rig.stop().await;
    });
}
