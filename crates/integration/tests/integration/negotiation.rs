use openremote_media::{
    CallError, Chroma, Codec, CodecCaps, DecodeCap, EncodeCap, HostInput, MouseButton, Size,
};
use openremote_proto::WireEnum;
use openremote_testkit::{InputCall, StreamCall, SystemCall};
use openremote_viewer::{Command, EndCause, Phase, Problem, ShellInput, SurfacePoint};

use crate::clock::{eventually, on_virtual_clock};
use crate::connect::tailnet_path;
use crate::rig::{Fakes, IPAD, Rig};
use crate::viewer::{Options, PATIENCE, Viewer};

const UHD: Size = Size::new(3_840, 2_160);
const FHD: Size = Size::new(1_920, 1_080);

type Format = (Codec, Chroma, u8);

const HEVC_444: Format = (Codec::Hevc, Chroma::Yuv444, 8);
const HEVC_422_10: Format = (Codec::Hevc, Chroma::Yuv422, 10);
const HEVC_420: Format = (Codec::Hevc, Chroma::Yuv420, 8);
const H264_420: Format = (Codec::H264, Chroma::Yuv420, 8);

struct Case {
    name: &'static str,
    host: Vec<(Format, Size)>,
    viewer: Vec<Format>,
    picked: Option<(Format, bool)>,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "both sides do 4:4:4, so text stays sharp without refine",
            host: vec![(HEVC_444, UHD), (H264_420, UHD)],
            viewer: vec![HEVC_444, H264_420],
            picked: Some((HEVC_444, false)),
        },
        Case {
            name: "an H.264-only viewer gets 4:2:0 with refine tiles",
            host: vec![(HEVC_444, UHD), (H264_420, UHD)],
            viewer: vec![H264_420],
            picked: Some((H264_420, true)),
        },
        Case {
            name: "10-bit 4:2:2 beats 4:2:0 when both sides have it",
            host: vec![(HEVC_420, UHD), (HEVC_422_10, UHD), (H264_420, UHD)],
            viewer: vec![HEVC_420, HEVC_422_10],
            picked: Some((HEVC_422_10, true)),
        },
        Case {
            name: "HEVC 4:2:0 beats H.264",
            host: vec![(HEVC_420, UHD), (H264_420, UHD)],
            viewer: vec![H264_420, HEVC_420],
            picked: Some((HEVC_420, true)),
        },
        Case {
            name: "an encoder too small for the display is skipped",
            host: vec![(HEVC_444, FHD), (H264_420, UHD)],
            viewer: vec![HEVC_444, H264_420],
            picked: Some((H264_420, true)),
        },
        Case {
            name: "nothing in common ends the session",
            host: vec![(HEVC_444, UHD), (H264_420, UHD)],
            viewer: vec![HEVC_422_10],
            picked: None,
        },
    ]
}

fn caps(host: &[(Format, Size)], viewer: &[Format]) -> (CodecCaps, CodecCaps) {
    let encode = host
        .iter()
        .map(|&((codec, chroma, bit_depth), max)| EncodeCap {
            codec,
            chroma,
            bit_depth,
            max,
            max_fps: 60,
            ltr: false,
        })
        .collect();
    let decode = viewer
        .iter()
        .map(|&(codec, chroma, bit_depth)| DecodeCap {
            codec,
            chroma,
            bit_depth,
            max: UHD,
        })
        .collect();
    (
        CodecCaps {
            encode,
            decode: Vec::new(),
            probed_with: "fake encoder".to_owned(),
        },
        CodecCaps {
            encode: Vec::new(),
            decode,
            probed_with: "fake decoder".to_owned(),
        },
    )
}

async fn negotiate(seed: u64, case: &Case) {
    let (host, viewer_caps) = caps(&case.host, &case.viewer);
    let fakes = Fakes::default();
    fakes.stream.set_caps(host);
    let rig = Rig::start_with(seed, tailnet_path(), fakes).await;
    let viewer = Viewer::spawn_with(
        &rig,
        IPAD,
        Options {
            decode: viewer_caps,
            ..Options::default()
        },
    );
    viewer.command(Command::Start { view_only: false });
    if let Some(((codec, chroma, bit_depth), refine)) = case.picked {
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(1).await;
        let started = viewer.streams().remove(0);
        let picked = (
            Codec::from_wire(started.codec).unwrap(),
            Chroma::from_wire(started.chroma).unwrap(),
            u8::try_from(started.bit_depth).unwrap(),
        );
        assert_eq!(
            (picked, started.refine),
            ((codec, chroma, bit_depth), refine),
            "{}",
            case.name
        );
        let requested = rig.fakes.stream.calls().into_iter().find_map(|call| match call {
            StreamCall::Start(request) => Some((request.codec, request.chroma, request.bit_depth)),
            _ => None,
        });
        assert_eq!(requested, Some((codec, chroma, bit_depth)), "{}", case.name);
    } else {
        let ended = Phase::Ended(EndCause::Problem(Problem::NoUsableCodec));
        viewer.reached(&ended).await;
        assert!(!rig.fakes.stream.is_streaming(), "{}", case.name);
    }
    rig.stop().await;
}

#[test]
fn negotiation_picks_the_best_format_both_sides_support() {
    for (seed, case) in (10..).zip(cases()) {
        on_virtual_clock(negotiate(seed, &case));
    }
}

#[test]
fn a_viewer_whose_presenter_cannot_show_the_stream_ends_with_no_usable_codec_instead_of_staying_black() {
    on_virtual_clock(async {
        let rig = Rig::start(52, tailnet_path()).await;
        let viewer = Viewer::spawn(&rig, IPAD);
        viewer
            .presenter()
            .expect("a presenter for the attached surface")
            .set_configure_error(Some(CallError::Unsupported));
        viewer.command(Command::Start { view_only: false });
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

#[test]
fn a_display_larger_than_every_encoder_is_streamed_scaled_to_fit_and_the_pointer_still_spans_it() {
    on_virtual_clock(async {
        let (host, viewer_caps) = caps(&[(HEVC_444, FHD)], &[HEVC_444]);
        let fakes = Fakes::default();
        fakes.stream.set_caps(host);
        let rig = Rig::start_with(53, tailnet_path(), fakes).await;
        let viewer = Viewer::spawn_with(
            &rig,
            IPAD,
            Options {
                decode: viewer_caps,
                ..Options::default()
            },
        );
        viewer.command(Command::Start { view_only: false });
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(1).await;
        let fitted = Size::new(1_728, 1_080);
        let started = viewer.streams().remove(0);
        assert_eq!(
            started.pixel_size.map(|size| (size.width, size.height)),
            Some((fitted.w, fitted.h))
        );
        assert!(!started.refine);
        let requested = rig.fakes.stream.calls().into_iter().find_map(|call| match call {
            StreamCall::Start(request) => Some(request.pixel_size),
            _ => None,
        });
        assert_eq!(requested, Some(fitted));
        viewer.input(ShellInput::Button {
            button: MouseButton::Left,
            down: true,
            at: SurfacePoint { x: 640.0, y: 360.0 },
        });
        let clicked = || {
            rig.fakes.input.calls().into_iter().find_map(|call| match call {
                InputCall::Inject(HostInput::Button { at, .. }) => Some(at),
                _ => None,
            })
        };
        eventually(PATIENCE, "the click reaches the host", || clicked().is_some()).await;
        let at = clicked().unwrap();
        assert!(at.x.abs_diff(32_768) <= 1 && at.y.abs_diff(32_768) <= 1, "{at:?}");
        rig.stop().await;
    });
}
