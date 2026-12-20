use std::time::Duration;

use openremote_media::{Chroma, Codec, CodecCaps, DecodeCap, Rect, Size, refine};
use openremote_testkit::{PresenterCall, StreamCall};
use openremote_viewer::{Command, Phase};
use tokio::time::Instant;

use crate::clock::{eventually, on_virtual_clock, pass};
use crate::connect::tailnet_path;
use crate::rig::{Fakes, IPAD, Rig};
use crate::viewer::{Options, PATIENCE, Viewer};

const STILL: Duration = Duration::from_millis(150);

fn h264_only() -> CodecCaps {
    CodecCaps {
        encode: Vec::new(),
        decode: vec![DecodeCap {
            codec: Codec::H264,
            chroma: Chroma::Yuv420,
            bit_depth: 8,
            max: Size::new(3_840, 2_160),
        }],
        probed_with: "fake decoder".to_owned(),
    }
}

fn refines(viewer: &Viewer) -> usize {
    viewer.presenter().map_or(0, |presenter| {
        presenter
            .calls()
            .iter()
            .filter(|call| matches!(call, PresenterCall::Refine(_)))
            .count()
    })
}

fn captures(rig: &Rig) -> usize {
    rig.fakes
        .stream
        .calls()
        .iter()
        .filter(|call| matches!(call, StreamCall::CaptureTiles(_)))
        .count()
}

fn assert_tiles_match_the_frame_on_screen(viewer: &Viewer) {
    let mut on_screen = None;
    for call in viewer.presenter().unwrap().calls() {
        match call {
            PresenterCall::Submit(frame) => on_screen = Some(frame.frame.to_le_bytes()[0]),
            PresenterCall::Refine(tile) => {
                let pixels = refine::decode(tile.rect, &tile.qoi).unwrap();
                assert_eq!(
                    Some(pixels[2]),
                    on_screen,
                    "a tile of another frame was shown at {:?}",
                    tile.rect
                );
            }
            _ => {}
        }
    }
}

#[test]
fn a_still_screen_is_refined_after_150_ms_and_motion_discards_stale_tiles() {
    on_virtual_clock(async {
        let fakes = Fakes::default();
        fakes.stream.set_damage(Some(vec![Rect::new(0, 0, 512, 256)]));
        let rig = Rig::start_with(60, tailnet_path(), fakes).await;
        let viewer = Viewer::spawn_with(
            &rig,
            IPAD,
            Options {
                decode: h264_only(),
                ..Options::default()
            },
        );
        viewer.command(Command::Start { view_only: false });
        viewer.reached(&Phase::Streaming).await;
        assert!(viewer.streams()[0].refine);
        viewer.shows_frames(30).await;
        assert_eq!(refines(&viewer), 0);

        rig.fakes.stream.set_still(true);
        let still_since = Instant::now();
        eventually(PATIENCE, "refine tiles are shown", || refines(&viewer) > 0).await;
        assert!(
            still_since.elapsed() >= STILL,
            "refined after {:?}",
            still_since.elapsed()
        );
        assert_eq!(captures(&rig), 1);

        rig.fakes.stream.set_still(false);
        pass(Duration::from_millis(100)).await;
        rig.fakes.stream.set_still(true);
        eventually(PATIENCE, "a second capture", || captures(&rig) == 2).await;
        rig.fakes.stream.set_still(false);
        pass(Duration::from_millis(500)).await;
        assert_eq!(captures(&rig), 2);
        assert_tiles_match_the_frame_on_screen(&viewer);
        rig.stop().await;
    });
}
