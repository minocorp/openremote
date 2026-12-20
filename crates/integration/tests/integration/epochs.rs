use openremote_media::{DisplayInfo, Point, Size};
use openremote_testkit::{FakeDisplays, PathProfile, StreamCall};
use openremote_viewer::{Command, Phase};

use crate::clock::{eventually, on_virtual_clock};
use crate::rig::{Fakes, IPAD, Rig};
use crate::viewer::{PATIENCE, Viewer};

const SIDE_DISPLAY: u32 = 2;

fn reordering_path() -> PathProfile {
    PathProfile {
        latency_us: 8_000,
        jitter_us: 3_000,
        reorder: 0.05,
        reorder_delay_us: 20_000,
        ..PathProfile::IDEAL
    }
}

fn two_displays() -> FakeDisplays {
    let displays = FakeDisplays::default();
    let mut list = displays.displays_now();
    list.push(DisplayInfo {
        id: SIDE_DISPLAY,
        name: "Side Display".to_owned(),
        pixel_size: Size::new(1_920, 1_080),
        logical_size: Size::new(1_920, 1_080),
        scale_milli: 1_000,
        refresh_millihz: 60_000,
        origin: Point { x: 2_560, y: 0 },
        is_primary: false,
        is_virtual: false,
    });
    displays.set_displays(list);
    displays
}

trait DisplaysNow {
    fn displays_now(&self) -> Vec<DisplayInfo>;
}

impl DisplaysNow for FakeDisplays {
    fn displays_now(&self) -> Vec<DisplayInfo> {
        openremote_media::DisplayBackend::displays(self)
    }
}

#[test]
fn switching_displays_starts_a_new_epoch_and_never_shows_a_frame_of_the_old_one_after_it() {
    on_virtual_clock(async {
        let fakes = Fakes {
            displays: two_displays(),
            ..Fakes::default()
        };
        let rig = Rig::start_with(40, reordering_path(), fakes).await;
        let viewer = Viewer::start(&rig, IPAD);
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(20).await;

        viewer.command(Command::SwitchDisplay(SIDE_DISPLAY));
        eventually(PATIENCE, "a second stream starts", || viewer.streams().len() == 2).await;
        let shown_before = viewer.shown().len();
        viewer.shows_frames(shown_before + 20).await;

        let streams = viewer.streams();
        assert_eq!(streams[0].display_id, 1);
        assert_eq!(streams[1].display_id, SIDE_DISPLAY);
        assert!(streams[1].epoch > streams[0].epoch);
        let new_epoch = u16::try_from(streams[1].epoch).unwrap();
        let shown = viewer.shown();
        assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{shown:?}");
        let switch = shown.iter().position(|frame| frame.epoch == new_epoch).unwrap();
        assert!(shown[switch].keyframe, "{:?}", shown[switch]);
        assert!(
            shown[switch..].iter().all(|frame| frame.epoch == new_epoch),
            "{shown:?}"
        );
        let starts: Vec<u32> = rig
            .fakes
            .stream
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                StreamCall::Start(request) => Some(request.display),
                _ => None,
            })
            .collect();
        assert_eq!(starts, [1, SIDE_DISPLAY]);
        rig.stop().await;
    });
}
