use openremote_proto::wire::EndReason;
use openremote_testkit::SystemCall;
use openremote_viewer::{Command, EndCause, Phase};

use crate::clock::{eventually, on_virtual_clock};
use crate::connect::tailnet_path;
use crate::rig::{IPAD, LAPTOP, Rig};
use crate::viewer::{Options, PATIENCE, Viewer};

#[test]
fn a_second_device_of_the_same_user_takes_over_without_ending_the_host_session() {
    on_virtual_clock(async {
        let rig = Rig::start(20, tailnet_path()).await;
        rig.set_path(LAPTOP, tailnet_path());
        let first = Viewer::start(&rig, IPAD);
        first.reached(&Phase::Streaming).await;
        first.shows_frames(5).await;
        let before = rig.fakes.system.calls().len();
        assert!(rig.fakes.system.calls().contains(&SystemCall::HoldAwake(true)));

        let second = Viewer::spawn_with(
            &rig,
            LAPTOP,
            Options {
                seed: 3,
                ..Options::default()
            },
        );
        second.command(Command::Start { view_only: false });
        eventually(PATIENCE, "the second viewer is offered a take-over", || {
            matches!(second.phase(), Some(Phase::AwaitingTakeOver { .. }))
        })
        .await;
        let Some(Phase::AwaitingTakeOver { busy }) = second.phase() else {
            unreachable!();
        };
        assert_eq!(busy.device_name, "iPad");
        assert!(busy.can_take_over);

        second.command(Command::TakeOver);
        second.reached(&Phase::Streaming).await;
        let taken = Phase::Ended(EndCause::Reason {
            reason: EndReason::TakenOver,
            by_device: "MacBook Air".to_owned(),
        });
        first.reached(&taken).await;
        second.shows_frames(5).await;

        let after: Vec<SystemCall> = rig.fakes.system.calls().split_off(before);
        assert!(
            !after.iter().any(|call| matches!(
                call,
                SystemCall::HoldAwake(_) | SystemCall::LockScreen | SystemCall::SetIndicator(None)
            )),
            "{after:?}"
        );
        assert!(
            after
                .iter()
                .any(|call| matches!(call, SystemCall::SetIndicator(Some(info)) if info.device_name == "MacBook Air")),
            "{after:?}"
        );
        let first_shown = first.shown().len();
        crate::clock::pass(std::time::Duration::from_millis(500)).await;
        assert_eq!(first.shown().len(), first_shown);
        rig.stop().await;
    });
}
