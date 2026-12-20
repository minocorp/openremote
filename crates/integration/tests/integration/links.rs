use std::time::Duration;

use openremote_proto::wire::EndReason;
use openremote_testkit::{FakeStream, PathProfile, RateLimit, StreamCall};
use openremote_viewer::{Command, EndCause, Phase, Update};

use crate::clock::{eventually, on_virtual_clock, pass};
use crate::rig::{IPAD, LAPTOP, Rig};
use crate::viewer::{Options, PATIENCE, Viewer};

const START_BPS: u32 = 10_000_000;

fn narrow(bits_per_second: u64) -> PathProfile {
    PathProfile {
        latency_us: 10_000,
        rate: Some(RateLimit {
            bits_per_second,
            burst_bytes: 16 * 1024,
            queue_bytes: 64 * 1024,
        }),
        ..PathProfile::IDEAL
    }
}

fn started_bitrates(stream: &FakeStream) -> Vec<u32> {
    stream
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            StreamCall::Start(request) => Some(request.bitrate),
            _ => None,
        })
        .collect()
}

fn remembered_bitrate(viewer: &Viewer) -> Option<u32> {
    viewer
        .updates()
        .into_iter()
        .rev()
        .find_map(|(_, update)| match update {
            Update::Remember(record) if record.last_bitrate_bps > 0 => Some(record.last_bitrate_bps),
            _ => None,
        })
}

fn bitrates(stream: &FakeStream) -> Vec<u32> {
    set_bitrates(stream.calls())
}

fn bitrates_since_start_of(stream: &FakeStream, epoch: u32) -> Vec<u32> {
    let calls = stream.calls();
    let started = calls
        .iter()
        .position(|call| matches!(call, StreamCall::Start(request) if u32::from(request.epoch) == epoch))
        .unwrap_or_else(|| panic!("the stream of epoch {epoch} never started"));
    set_bitrates(calls.into_iter().skip(started))
}

fn set_bitrates(calls: impl IntoIterator<Item = StreamCall>) -> Vec<u32> {
    calls
        .into_iter()
        .filter_map(|call| match call {
            StreamCall::SetBitrate(bps) => Some(bps),
            _ => None,
        })
        .collect()
}

#[test]
fn a_viewer_taking_over_from_a_slow_link_keeps_its_own_bandwidth_estimate() {
    on_virtual_clock(async {
        let far = PathProfile {
            latency_us: 100_000,
            ..PathProfile::IDEAL
        };
        let rig = Rig::start(40, narrow(1_500_000)).await;
        rig.set_path(LAPTOP, far);
        let first = Viewer::start(&rig, IPAD);
        first.reached(&Phase::Streaming).await;
        pass(Duration::from_secs(8)).await;
        let settled = *bitrates(&rig.fakes.stream)
            .last()
            .expect("the first viewer's rate settled");
        assert!(
            settled <= 1_500_000,
            "settled at {settled} bps on a 1.5 Mbps path"
        );

        let second = Viewer::spawn_with(
            &rig,
            LAPTOP,
            Options {
                seed: 4,
                ..Options::default()
            },
        );
        second.command(Command::Start { view_only: false });
        eventually(PATIENCE, "the second viewer is offered a take-over", || {
            matches!(second.phase(), Some(Phase::AwaitingTakeOver { .. }))
        })
        .await;
        second.command(Command::TakeOver);
        second.reached(&Phase::Streaming).await;
        let epoch = second
            .streams()
            .first()
            .expect("the taken-over stream started")
            .epoch;
        first
            .reached(&Phase::Ended(EndCause::Reason {
                reason: EndReason::TakenOver,
                by_device: "MacBook Air".to_owned(),
            }))
            .await;
        pass(Duration::from_secs(4)).await;
        let after = bitrates_since_start_of(&rig.fakes.stream, epoch);
        let lowest = after.iter().copied().min().unwrap_or(START_BPS);
        assert!(
            lowest >= START_BPS / 2,
            "the far viewer fell to {lowest} bps on an unlimited path: {after:?}"
        );
        assert!(
            after.last().is_some_and(|&bps| bps > START_BPS),
            "the far viewer never grew past the start rate: {after:?}"
        );
        second.shows_frames(100).await;
        rig.stop().await;
    });
}

#[test]
fn the_next_session_starts_from_the_bitrate_the_last_one_settled_at() {
    on_virtual_clock(async {
        let rig = Rig::start(41, narrow(2_000_000)).await;
        rig.set_path(LAPTOP, narrow(2_000_000));
        let first = Viewer::start(&rig, IPAD);
        first.reached(&Phase::Streaming).await;
        pass(Duration::from_secs(21)).await;
        let remembered = remembered_bitrate(&first).expect("the settled bitrate was remembered");
        assert!(
            remembered < 2_000_000,
            "remembered {remembered} bps for a 2 Mbps path"
        );
        first.command(Command::Disconnect);
        first
            .reached(&Phase::Ended(EndCause::Reason {
                reason: EndReason::ViewerLeft,
                by_device: String::new(),
            }))
            .await;
        assert_eq!(started_bitrates(&rig.fakes.stream), [START_BPS]);

        let second = Viewer::spawn_with(
            &rig,
            LAPTOP,
            Options {
                seed: 5,
                last_bitrate_bps: remembered,
                ..Options::default()
            },
        );
        second.command(Command::Start { view_only: false });
        second.reached(&Phase::Streaming).await;
        assert_eq!(started_bitrates(&rig.fakes.stream), [START_BPS, remembered]);
        second.shows_frames(30).await;
        rig.stop().await;
    });
}
