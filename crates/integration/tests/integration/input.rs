use std::time::Duration;

use openremote_media::{HostInput, MouseButton, ScrollPhase, ScrollUnit};
use openremote_proto::wire::Os;
use openremote_testkit::{FakeInput, InputCall, PathProfile};
use openremote_viewer::{Command, EndCause, Phase, ShellInput, SurfacePoint};

use crate::clock::{eventually, on_virtual_clock, pass};
use crate::connect::tailnet_path;
use crate::rig::{GUEST, IPAD, Rig};
use crate::viewer::{Options, PATIENCE, Viewer};

const KEY_A: u32 = 0x04;
const KEY_B: u32 = 0x05;
const USAGE_A: u32 = 0x0007_0004;
const USAGE_B: u32 = 0x0007_0005;
const FRAME: Duration = Duration::from_millis(17);

fn point(x: f32, y: f32) -> SurfacePoint {
    SurfacePoint { x, y }
}

fn key(code: u32, down: bool) -> ShellInput {
    ShellInput::Key {
        code,
        down,
        repeat: false,
    }
}

fn click(down: bool, at: SurfacePoint) -> ShellInput {
    ShellInput::Button {
        button: MouseButton::Left,
        down,
        at,
    }
}

fn wheel(dy: f32, unit: ScrollUnit, at: SurfacePoint) -> ShellInput {
    ShellInput::Scroll {
        dx: 0.0,
        dy,
        unit,
        phase: ScrollPhase::Changed,
        at,
    }
}

fn injected(input: &FakeInput) -> Vec<HostInput> {
    input
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            InputCall::Inject(input) => Some(input),
            _ => None,
        })
        .collect()
}

fn without_moves(inputs: &[HostInput]) -> Vec<HostInput> {
    inputs
        .iter()
        .filter(|input| !matches!(input, HostInput::PointerMove(_)))
        .copied()
        .collect()
}

fn without_button_moves(inputs: &[HostInput]) -> Vec<HostInput> {
    inputs
        .iter()
        .enumerate()
        .filter(|(index, input)| match (input, inputs.get(index + 1)) {
            (HostInput::PointerMove(at), Some(HostInput::Button { at: pressed, .. })) => at != pressed,
            _ => true,
        })
        .map(|(_, input)| *input)
        .collect()
}

fn reordering() -> PathProfile {
    PathProfile {
        latency_us: 10_000,
        jitter_us: 2_000,
        reorder: 0.3,
        reorder_delay_us: 30_000,
        ..PathProfile::IDEAL
    }
}

async fn streaming(rig: &Rig, options: Options) -> Viewer {
    let viewer = Viewer::spawn_with(rig, IPAD, options);
    viewer.command(Command::Start { view_only: false });
    viewer.reached(&Phase::Streaming).await;
    viewer.shows_frames(1).await;
    viewer
}

#[test]
fn keys_buttons_and_scrolls_reach_the_host_in_the_order_they_were_made() {
    on_virtual_clock(async {
        let rig = Rig::start(50, reordering()).await;
        let viewer = streaming(&rig, Options::default()).await;
        let at = point(640.0, 360.0);
        let script = [
            key(KEY_A, true),
            click(true, at),
            key(KEY_A, false),
            wheel(1.0, ScrollUnit::Line, at),
            click(false, at),
            key(KEY_B, true),
            wheel(-3.0, ScrollUnit::Pixel, at),
            key(KEY_B, false),
        ];
        for input in script {
            viewer.input(input);
        }
        eventually(PATIENCE, "all input reaches the host", || {
            without_moves(&injected(&rig.fakes.input)).len() >= 8
        })
        .await;
        let kinds: Vec<String> = without_moves(&injected(&rig.fakes.input))
            .iter()
            .map(|input| match input {
                HostInput::Key { usage, down } => format!("key {usage:#x} {down}"),
                HostInput::Button { down, .. } => format!("button {down}"),
                HostInput::Scroll { dy, unit, .. } => format!("scroll {dy} {unit:?}"),
                HostInput::PointerMove(_) => unreachable!(),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                format!("key {USAGE_A:#x} true"),
                "button true".to_owned(),
                format!("key {USAGE_A:#x} false"),
                "scroll 120 Line".to_owned(),
                "button false".to_owned(),
                format!("key {USAGE_B:#x} true"),
                "scroll -3 Pixel".to_owned(),
                format!("key {USAGE_B:#x} false"),
            ]
        );
        rig.stop().await;
    });
}

#[test]
fn a_pointer_move_that_arrives_after_a_newer_click_is_dropped() {
    on_virtual_clock(async {
        let rig = Rig::start(51, reordering()).await;
        let viewer = streaming(&rig, Options::default()).await;
        let rounds: u16 = 40;
        for round in 0..rounds {
            let x = 100.0 + f32::from(round) * 25.0;
            viewer.input(ShellInput::Pointer(point(x, 100.0)));
            pass(FRAME).await;
            viewer.input(click(true, point(x, 600.0)));
            viewer.input(click(false, point(x, 600.0)));
            pass(FRAME).await;
        }
        eventually(PATIENCE, "every click reaches the host", || {
            without_moves(&injected(&rig.fakes.input)).len() >= usize::from(rounds) * 2
        })
        .await;
        pass(Duration::from_millis(200)).await;
        let inputs = without_button_moves(&injected(&rig.fakes.input));
        let hover_y = inputs
            .iter()
            .find_map(|input| match input {
                HostInput::PointerMove(at) => Some(at.y),
                _ => None,
            })
            .unwrap();
        let mut newest_click_x = None;
        let mut hovers = 0;
        for input in &inputs {
            match input {
                HostInput::Button { down: true, at, .. } => newest_click_x = Some(at.x),
                HostInput::PointerMove(at) if at.y == hover_y => {
                    hovers += 1;
                    assert!(
                        newest_click_x.is_none_or(|clicked| at.x > clicked),
                        "a stale move to {at:?} was applied after a click at x {newest_click_x:?}"
                    );
                }
                _ => {}
            }
        }
        assert!(hovers > 0);
        assert!(hovers < usize::from(rounds), "no move was ever stale: {hovers}");
        rig.stop().await;
    });
}

#[test]
fn a_view_only_viewer_never_moves_the_host_pointer_or_presses_keys() {
    on_virtual_clock(async {
        let rig = Rig::start(52, tailnet_path()).await;
        rig.set_path(GUEST, tailnet_path());
        let guest = Viewer::spawn_with(
            &rig,
            GUEST,
            Options {
                seed: 4,
                ..Options::default()
            },
        );
        guest.command(Command::Start { view_only: false });
        guest.reached(&Phase::Streaming).await;
        guest.shows_frames(1).await;
        let at = point(100.0, 100.0);
        for input in [
            key(KEY_A, true),
            key(KEY_A, false),
            ShellInput::Pointer(at),
            click(true, at),
            click(false, at),
            wheel(1.0, ScrollUnit::Line, at),
        ] {
            guest.input(input);
            pass(FRAME).await;
        }
        pass(Duration::from_millis(500)).await;
        assert_eq!(injected(&rig.fakes.input), []);
        assert_eq!(
            rig.status().current.map(|session| session.role),
            Some(openremote_proto::wire::Role::View as i32)
        );
        rig.stop().await;
    });
}

#[test]
fn an_owner_who_asks_for_view_only_sends_no_input() {
    on_virtual_clock(async {
        let rig = Rig::start(53, tailnet_path()).await;
        let viewer = Viewer::spawn(&rig, IPAD);
        viewer.command(Command::Start { view_only: true });
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(1).await;
        viewer.input(key(KEY_A, true));
        viewer.input(click(true, point(10.0, 10.0)));
        pass(Duration::from_millis(500)).await;
        assert_eq!(injected(&rig.fakes.input), []);
        rig.stop().await;
    });
}

#[test]
fn keys_still_held_are_released_on_the_host_when_the_viewer_disconnects() {
    on_virtual_clock(async {
        let rig = Rig::start(54, tailnet_path()).await;
        let viewer = streaming(&rig, Options::default()).await;
        viewer.input(key(KEY_A, true));
        viewer.input(click(true, point(10.0, 10.0)));
        eventually(PATIENCE, "the presses reach the host", || {
            without_moves(&injected(&rig.fakes.input)).len() == 2
        })
        .await;
        assert!(!rig.fakes.input.calls().contains(&InputCall::ReleaseAll));
        viewer.command(Command::Disconnect);
        viewer
            .reached(&Phase::Ended(EndCause::Reason {
                reason: openremote_proto::wire::EndReason::ViewerLeft,
                by_device: String::new(),
            }))
            .await;
        eventually(PATIENCE, "the host releases everything", || {
            rig.fakes.input.calls().last() == Some(&InputCall::ReleaseAll)
        })
        .await;
        rig.stop().await;
    });
}

#[test]
fn keys_still_held_are_released_on_the_host_when_the_path_is_lost() {
    on_virtual_clock(async {
        let rig = Rig::start(55, tailnet_path()).await;
        let viewer = streaming(&rig, Options::default()).await;
        viewer.input(key(KEY_A, true));
        eventually(PATIENCE, "the press reaches the host", || {
            !injected(&rig.fakes.input).is_empty()
        })
        .await;
        rig.pair.switch_path(PathProfile {
            loss: 1.0,
            ..tailnet_path()
        });
        eventually(Duration::from_secs(12), "the host releases everything", || {
            rig.fakes.input.calls().contains(&InputCall::ReleaseAll)
        })
        .await;
        rig.stop().await;
    });
}

#[test]
fn one_wheel_notch_arrives_at_the_host_as_120_on_every_viewer_os() {
    let notches = [
        (Os::Macos, 1.0),
        (Os::Ipados, 1.0),
        (Os::Linux, 1.0),
        (Os::Windows, 120.0),
    ];
    for (seed, (os, notch)) in (56..).zip(notches) {
        on_virtual_clock(async move {
            let rig = Rig::start(seed, tailnet_path()).await;
            let viewer = streaming(
                &rig,
                Options {
                    os,
                    ..Options::default()
                },
            )
            .await;
            viewer.input(wheel(notch, ScrollUnit::Line, point(640.0, 360.0)));
            eventually(PATIENCE, "the scroll reaches the host", || {
                !without_moves(&injected(&rig.fakes.input)).is_empty()
            })
            .await;
            let scrolls = without_moves(&injected(&rig.fakes.input));
            assert!(
                matches!(
                    scrolls.as_slice(),
                    [HostInput::Scroll {
                        dx: 0,
                        dy: 120,
                        unit: ScrollUnit::Line,
                        ..
                    }]
                ),
                "{os:?}: {scrolls:?}"
            );
            rig.stop().await;
        });
    }
}
