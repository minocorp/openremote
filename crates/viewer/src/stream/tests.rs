use std::time::Duration;

use bytes::Bytes;
use openremote_media::{Chroma, Codec};
use openremote_proto::datagram::{TimeReply, TimeRequest};
use openremote_testkit::{FakeClock, FrameStamp, Harness};
use openremote_transport::{OutgoingFrame, Pacer, PacerAction, PacerConfig, PacerEvent};

use super::*;

const SIZE: Size = Size::new(1920, 1080);

fn harness(audio: bool) -> Harness<Playback> {
    Harness::new(Playback::new(audio), FakeClock::starting_at(1_000), |_| {
        PlaybackEvent::Tick
    })
}

fn started(epoch: u32) -> wire::StreamStarted {
    wire::StreamStarted {
        epoch,
        display_id: 1,
        codec: wire::Codec::Hevc as i32,
        chroma: wire::Chroma::Chroma444 as i32,
        bit_depth: 8,
        pixel_size: Some(SIZE.into()),
        max_fps: 60,
        color: wire::ColorSpace::DisplayP3 as i32,
        recovery: wire::Recovery::Keyframe as i32,
        refine: true,
    }
}

fn params() -> StreamParams {
    StreamParams {
        codec: Codec::Hevc,
        chroma: Chroma::Yuv444,
        bit_depth: 8,
        pixel_size: SIZE,
        fps: 60,
        color: ColorSpace::DisplayP3,
        ltr: false,
    }
}

fn host_datagrams(epoch: u16, frames: std::ops::Range<u32>, capture_us: u64) -> Vec<HostDatagram> {
    let mut pacer = Pacer::new(PacerConfig {
        max_datagram_size: 1_200,
        target_bps: 100_000_000,
        srtt_us: 30_000,
        fec: false,
    });
    let mut actions = Vec::new();
    for frame in frames {
        let stamp = FrameStamp {
            epoch,
            frame,
            keyframe: frame == 0,
        };
        let flags = if stamp.keyframe {
            FrameFlags::KEYFRAME
        } else {
            FrameFlags::NONE
        };
        let data = stamp.payload(3_000);
        pacer.handle(
            capture_us,
            PacerEvent::Frame(OutgoingFrame {
                epoch,
                frame,
                flags,
                capture_us,
                data,
            }),
            &mut actions,
        );
    }
    let mut now_us = capture_us + 500;
    while pacer.next_deadline().is_some() {
        pacer.handle(
            now_us,
            PacerEvent::Tick {
                send_buffer_space: 1 << 20,
            },
            &mut actions,
        );
        now_us += 100;
    }
    actions
        .into_iter()
        .filter_map(|action| match action {
            PacerAction::Send { datagram, .. } => HostDatagram::parse(datagram).ok(),
            _ => None,
        })
        .collect()
}

fn presented(actions: &[PlaybackAction]) -> Vec<&PresentCommand> {
    actions
        .iter()
        .filter_map(|action| match action {
            PlaybackAction::Present(command) => Some(command),
            _ => None,
        })
        .collect()
}

fn frames(actions: &[PlaybackAction]) -> Vec<u32> {
    presented(actions)
        .into_iter()
        .filter_map(|command| match command {
            PresentCommand::Frame(frame) => Some(frame.frame),
            _ => None,
        })
        .collect()
}

#[test]
fn a_started_stream_configures_the_presenter_and_delivers_frames_in_order() {
    let mut playback = harness(false);
    let actions = playback.feed(PlaybackEvent::StreamStarted(started(1)));
    assert_eq!(presented(&actions), [&PresentCommand::Configure(params())]);
    let mut delivered = Vec::new();
    for datagram in host_datagrams(1, 0..5, 500) {
        delivered.extend(playback.feed(PlaybackEvent::Datagram(datagram)));
    }
    assert_eq!(frames(&delivered), [0, 1, 2, 3, 4]);
    let PresentCommand::Frame(first) = presented(&delivered)[0] else {
        panic!("{delivered:?}");
    };
    assert!(first.keyframe);
    assert_eq!(
        FrameStamp::read(&first.data),
        Some(FrameStamp {
            epoch: 1,
            frame: 0,
            keyframe: true
        })
    );
}

#[test]
fn fragments_that_arrive_before_their_stream_starts_are_held() {
    let mut playback = harness(false);
    let mut delivered = Vec::new();
    for datagram in host_datagrams(2, 0..2, 500) {
        delivered.extend(playback.feed(PlaybackEvent::Datagram(datagram)));
    }
    assert_eq!(frames(&delivered), Vec::<u32>::new());
    let actions = playback.feed(PlaybackEvent::StreamStarted(started(2)));
    assert_eq!(frames(&actions), [0, 1]);
}

#[test]
fn a_change_invalidates_the_screen_and_drops_older_refine_tiles() {
    let mut playback = harness(false);
    playback.feed(PlaybackEvent::StreamStarted(started(1)));
    let dirty = wire::FrameDirty {
        epoch: 1,
        frame: 8,
        rects: vec![wire::Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        }],
    };
    let actions = playback.feed(PlaybackEvent::FrameDirty(dirty));
    assert_eq!(
        presented(&actions),
        [&PresentCommand::Invalidate(vec![Rect::new(0, 0, 100, 100)])]
    );
    let tile = |x| wire::RefineTile {
        rect: Some(wire::Rect {
            x,
            y: 0,
            width: 256,
            height: 256,
        }),
        qoi: Bytes::from_static(b"qoif"),
    };
    let stale = playback.feed(PlaybackEvent::Refine {
        epoch: 1,
        frame: 7,
        tile: tile(0),
    });
    assert_eq!(stale, []);
    let elsewhere = playback.feed(PlaybackEvent::Refine {
        epoch: 1,
        frame: 7,
        tile: tile(512),
    });
    assert_eq!(
        presented(&elsewhere),
        [&PresentCommand::Refine(RefineTile {
            rect: Rect::new(512, 0, 256, 256),
            qoi: Bytes::from_static(b"qoif")
        })]
    );
    let fresh = playback.feed(PlaybackEvent::Refine {
        epoch: 1,
        frame: 8,
        tile: tile(0),
    });
    assert_eq!(presented(&fresh).len(), 1);
}

#[test]
fn every_second_the_viewer_reports_and_samples_stats() {
    let mut playback = harness(false);
    playback.feed(PlaybackEvent::StreamStarted(started(1)));
    playback.feed(PlaybackEvent::Presented(PresentReport {
        stats: PresentStats {
            decode_us_p50: 2_000,
            present_us_p50: 4_000,
            frames_shown: 58,
            frames_superseded: 2,
            decode_backlog_max: 1,
        },
        backlog_max: 3,
    }));
    playback.feed(PlaybackEvent::Path(Route::Direct));
    playback.feed(PlaybackEvent::Rtt { srtt_us: 12_000 });
    let fired: Vec<PlaybackAction> = playback
        .advance(Duration::from_secs(1))
        .into_iter()
        .map(|(_, action)| action)
        .collect();
    let report = fired.iter().find_map(|action| match action {
        PlaybackAction::Control(wire::client_message::Msg::ViewerReport(report)) => Some(report),
        _ => None,
    });
    assert_eq!(
        report,
        Some(&wire::ViewerReport {
            decode_us_p50: 2_000,
            present_us_p50: 4_000,
            frames_shown: 58,
            frames_superseded: 2,
            decode_backlog_max: 3,
        })
    );
    let sample = fired.iter().find_map(|action| match action {
        PlaybackAction::Stats(sample) => Some(*sample),
        _ => None,
    });
    let sample = sample.unwrap();
    assert_eq!((sample.rtt_us, sample.path), (12_000, Some(Route::Direct)));
    assert!(fired.contains(&PlaybackAction::MeasureRtt));
    assert!(fired.contains(&PlaybackAction::Present(PresentCommand::Report)));
}

#[test]
fn time_is_synchronised_every_second_and_used_for_the_latency_split() {
    let mut playback = harness(false);
    let actions = playback.feed(PlaybackEvent::StreamStarted(started(1)));
    let request = actions.iter().find_map(|action| match action {
        PlaybackAction::Datagram(ViewerDatagram::TimeRequest(request)) => Some(*request),
        _ => None,
    });
    assert_eq!(request, Some(TimeRequest { t1: 1_000 }));
    playback.advance(Duration::from_millis(10));
    let host_offset = 50_000_000;
    let reply = HostDatagram {
        tseq: 0,
        payload: HostPayload::TimeReply(TimeReply {
            t1: 1_000,
            t2: 6_000 + host_offset,
            t3: 6_000 + host_offset,
        }),
    };
    playback.feed(PlaybackEvent::Datagram(reply));
    let captured_on_host = 9_000 + host_offset;
    let mut delivered = Vec::new();
    for mut datagram in host_datagrams(1, 0..1, captured_on_host) {
        datagram.tseq += 1;
        delivered.extend(playback.feed(PlaybackEvent::Datagram(datagram)));
    }
    let PresentCommand::Frame(frame) = presented(&delivered)[0] else {
        panic!("{delivered:?}");
    };
    assert_eq!(frame.capture_us, 9_000);
    let fired: Vec<PlaybackAction> = playback
        .advance(Duration::from_secs(1))
        .into_iter()
        .map(|(_, action)| action)
        .collect();
    let latency = fired.iter().find_map(|action| match action {
        PlaybackAction::Stats(sample) => sample.latency,
        _ => None,
    });
    let latency = latency.unwrap();
    assert_eq!(latency.host_us, 500);
    assert_eq!(latency.network_us, 11_000 - 9_000 - 500);
    let requests = fired
        .iter()
        .filter(|action| matches!(action, PlaybackAction::Datagram(ViewerDatagram::TimeRequest(_))))
        .count();
    assert_eq!(requests, 1);
}

#[test]
fn audio_goes_to_the_player_only_when_both_sides_support_it() {
    let packet = HostDatagram {
        tseq: 0,
        payload: HostPayload::Audio(AudioPacket {
            flags: 0,
            audio_seq: 1,
            capture_us: 0,
            payload: Bytes::from_static(&[1, 2, 3]),
        }),
    };
    let with_audio = harness(true).feed(PlaybackEvent::Datagram(packet.clone()));
    assert!(matches!(
        &with_audio[..],
        [PlaybackAction::Audio(AudioPacket { audio_seq: 1, .. })]
    ));
    assert_eq!(harness(false).feed(PlaybackEvent::Datagram(packet)), []);
}

#[test]
fn host_cursor_positions_are_passed_on() {
    let position = CursorPosition {
        display: 1,
        x: 5,
        y: 6,
        applied_input_seq: 3,
    };
    let datagram = HostDatagram {
        tseq: 0,
        payload: HostPayload::Cursor(position),
    };
    assert_eq!(
        harness(false).feed(PlaybackEvent::Datagram(datagram)),
        [PlaybackAction::Cursor(position)]
    );
}

#[test]
fn a_new_surface_gets_the_stream_settings_and_asks_for_a_keyframe() {
    let mut playback = harness(false);
    assert_eq!(playback.feed(PlaybackEvent::SurfaceAttached), []);
    playback.feed(PlaybackEvent::StreamStarted(started(4)));
    for datagram in host_datagrams(4, 0..3, 500) {
        playback.feed(PlaybackEvent::Datagram(datagram));
    }
    assert_eq!(
        playback.feed(PlaybackEvent::SurfaceAttached),
        [
            PlaybackAction::Present(PresentCommand::Configure(params())),
            PlaybackAction::Control(wire::client_message::Msg::KeyframeRequest(
                wire::KeyframeRequest {
                    epoch: 4,
                    last_good_frame: 2
                }
            ))
        ]
    );
}

#[test]
fn a_presenter_that_wants_a_keyframe_asks_the_host_once_and_gets_no_more_delta_frames() {
    let mut playback = harness(false);
    playback.feed(PlaybackEvent::StreamStarted(started(4)));
    for datagram in host_datagrams(4, 0..3, 500) {
        playback.feed(PlaybackEvent::Datagram(datagram));
    }
    assert_eq!(
        playback.feed(PlaybackEvent::KeyframeWanted),
        [PlaybackAction::Control(
            wire::client_message::Msg::KeyframeRequest(wire::KeyframeRequest {
                epoch: 4,
                last_good_frame: 2
            })
        )]
    );
    assert_eq!(playback.feed(PlaybackEvent::KeyframeWanted), []);
    let mut later = Vec::new();
    for datagram in host_datagrams(4, 3..6, 900) {
        later.extend(playback.feed(PlaybackEvent::Datagram(datagram)));
    }
    assert_eq!(frames(&later), Vec::<u32>::new());
}

#[test]
fn a_keyframe_wanted_before_the_stream_starts_changes_nothing() {
    let mut playback = harness(false);
    assert_eq!(playback.feed(PlaybackEvent::KeyframeWanted), []);
}

#[test]
fn a_stream_with_an_unknown_codec_is_not_configured() {
    let mut playback = harness(false);
    let mut unknown = started(1);
    unknown.codec = 9;
    let actions = playback.feed(PlaybackEvent::StreamStarted(unknown));
    assert_eq!(presented(&actions), Vec::<&PresentCommand>::new());
    assert_eq!(playback.machine().params(), None);
}

#[test]
fn epochs_wrap_onto_the_sixteen_bit_datagram_field() {
    assert_eq!(wire_epoch(65_537), 1);
    assert_eq!(wire_epoch(7), 7);
}
