use std::collections::BTreeSet;

use openremote_media::refine::DirtyGrid;
use openremote_media::{Bytes, CursorPosition, CursorShape, EncodedFrame, Rect, RefineTile, Size};
use openremote_proto::StateMachine;
use openremote_proto::datagram::{
    AudioPacket, CursorPosition as CursorDatagram, FrameFlags, HostPayload, ViewerDatagram,
};
use openremote_proto::wire::{self, CursorSet, FrameDirty, HostEvent, RefineHeader, host_event};
use openremote_transport::{
    OutgoingFrame, Pacer, PacerAction, PacerConfig, PacerEvent, RateAction, RateConfig, RateController,
    RateEvent, Scale, time_reply,
};

use crate::machine::HostSignal;

const STILL_US: u64 = 150_000;
const STATS_US: u64 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EpochInfo {
    pub(crate) epoch: u16,
    pub(crate) full_size: Size,
    pub(crate) max_fps: u32,
    pub(crate) ltr: bool,
    pub(crate) refine: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TransportStats {
    pub(crate) send_buffer_space: usize,
    pub(crate) srtt_us: u64,
    pub(crate) lost_bytes_total: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MediaSignal {
    Epoch(EpochInfo),
    KeyframeRequest,
    ViewerReport(u32),
    DataSaver(bool),
    Frame(EncodedFrame),
    Dirty {
        epoch: u16,
        frame: u32,
        rects: Vec<Rect>,
    },
    CursorShape(CursorShape),
    CursorPosition(CursorPosition),
    Tiles {
        epoch: u16,
        frame: u32,
        tiles: Vec<RefineTile>,
    },
    Datagram(ViewerDatagram),
    Audio {
        capture_us: u64,
        payload: Bytes,
    },
    InputApplied(u32),
    Tick(TransportStats),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StreamCall {
    SetBitrate(u32),
    SetFps(u32),
    HoldEncoding(bool),
    RequestKeyframe,
    ReferenceLtr(u32),
    CaptureTiles(Vec<Rect>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RefineOp {
    Send {
        header: RefineHeader,
        tiles: Vec<wire::RefineTile>,
    },
    Reset,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MediaCommand {
    Datagram(Bytes),
    Event(HostEvent),
    Refine(RefineOp),
    Stream(StreamCall),
    CongestionTarget(u32),
    Host(HostSignal),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct MediaConfig {
    pub(crate) max_datagram_size: usize,
    pub(crate) fec: bool,
    pub(crate) audio: bool,
    pub(crate) data_saver: bool,
    pub(crate) start_bps: u32,
    pub(crate) input_seq: u32,
}

#[derive(Debug)]
struct Refine {
    grid: DirtyGrid,
    captured_us: u64,
    capturing: bool,
    open: bool,
}

#[derive(Debug, Default)]
struct Cursor {
    known: BTreeSet<u64>,
    current: Option<u64>,
    visible: bool,
}

#[derive(Debug)]
pub(crate) struct MediaMachine {
    pacer: Pacer,
    rate: RateController,
    epoch: Option<EpochInfo>,
    ladder: Option<(Size, u32)>,
    first_queued: bool,
    first_reported: bool,
    acked_ltr: Option<u32>,
    cursor: Cursor,
    applied_input_seq: u32,
    refine: Option<Refine>,
    audio: bool,
    audio_seq: u32,
    srtt_us: u64,
    stats_at_us: u64,
}

impl MediaMachine {
    pub(crate) fn new(config: MediaConfig) -> Self {
        Self {
            pacer: Pacer::new(PacerConfig {
                max_datagram_size: config.max_datagram_size,
                target_bps: config.start_bps,
                srtt_us: 0,
                fec: false,
            }),
            rate: RateController::new(RateConfig {
                start_bps: Some(config.start_bps),
                fec_allowed: config.fec,
                data_saver: config.data_saver,
            }),
            epoch: None,
            ladder: None,
            first_queued: false,
            first_reported: false,
            acked_ltr: None,
            cursor: Cursor::default(),
            applied_input_seq: config.input_seq,
            refine: None,
            audio: config.audio,
            audio_seq: 0,
            srtt_us: 0,
            stats_at_us: 0,
        }
    }

    fn current(&self, epoch: u16) -> bool {
        self.epoch.is_some_and(|info| info.epoch == epoch)
    }

    fn begin(&mut self, now_us: u64, info: EpochInfo, out: &mut Vec<MediaCommand>) {
        self.epoch = Some(info);
        self.first_queued = false;
        self.first_reported = false;
        self.acked_ltr = None;
        self.refine = info.refine.then(|| {
            let mut grid = DirtyGrid::new(info.full_size);
            grid.mark(Rect {
                x: 0,
                y: 0,
                w: info.full_size.w,
                h: info.full_size.h,
            });
            Refine {
                grid,
                captured_us: now_us,
                capturing: false,
                open: false,
            }
        });
        let ladder = (info.full_size, info.max_fps);
        if self.ladder != Some(ladder) {
            self.ladder = Some(ladder);
            self.rate(
                now_us,
                RateEvent::Stream {
                    width: info.full_size.w,
                    height: info.full_size.h,
                    max_fps: info.max_fps,
                },
                out,
            );
            if let Some(quality) = self.rate.quality().filter(|quality| quality.scale != Scale::Full) {
                out.push(MediaCommand::Host(HostSignal::Rescale(quality.scale)));
            }
        }
    }

    fn frame(&mut self, now_us: u64, frame: EncodedFrame, out: &mut Vec<MediaCommand>) {
        let Some(info) = self.epoch.filter(|info| info.epoch == frame.epoch) else {
            return;
        };
        self.moved(now_us, out);
        if !self.first_queued {
            self.first_queued = true;
            if let Some(fps) = self
                .rate
                .quality()
                .map(|quality| quality.fps)
                .filter(|&fps| fps < info.max_fps)
            {
                out.push(MediaCommand::Stream(StreamCall::SetFps(fps)));
            }
        }
        let mut flags = FrameFlags::NONE;
        if frame.keyframe {
            flags = flags.with(FrameFlags::KEYFRAME);
        }
        if frame.ltr {
            flags = flags.with(FrameFlags::LTR);
        }
        self.pace(
            now_us,
            PacerEvent::Frame(OutgoingFrame {
                epoch: frame.epoch,
                frame: frame.frame,
                flags,
                capture_us: frame.capture_us,
                data: frame.data,
            }),
            out,
        );
    }

    fn moved(&mut self, now_us: u64, out: &mut Vec<MediaCommand>) {
        if let Some(refine) = self.refine.as_mut() {
            refine.captured_us = now_us;
            if refine.open {
                refine.open = false;
                out.push(MediaCommand::Refine(RefineOp::Reset));
            }
        }
    }

    fn dirty(&mut self, now_us: u64, epoch: u16, frame: u32, rects: Vec<Rect>, out: &mut Vec<MediaCommand>) {
        if !self.current(epoch) || self.refine.is_none() {
            return;
        }
        self.moved(now_us, out);
        if let Some(refine) = self.refine.as_mut() {
            for &rect in &rects {
                refine.grid.mark(rect);
            }
        }
        out.push(event(host_event::Event::FrameDirty(FrameDirty {
            epoch: u32::from(epoch),
            frame,
            rects: rects.into_iter().map(Into::into).collect(),
        })));
    }

    fn tiles(&mut self, epoch: u16, frame: u32, tiles: Vec<RefineTile>, out: &mut Vec<MediaCommand>) {
        let current = self.current(epoch);
        let Some(refine) = self.refine.as_mut().filter(|refine| current && refine.capturing) else {
            return;
        };
        refine.capturing = false;
        if tiles.is_empty() {
            return;
        }
        refine.open = true;
        out.push(MediaCommand::Refine(RefineOp::Send {
            header: RefineHeader {
                epoch: u32::from(epoch),
                frame,
            },
            tiles: tiles.into_iter().map(Into::into).collect(),
        }));
    }

    fn cursor_shape(&mut self, shape: &CursorShape, out: &mut Vec<MediaCommand>) {
        if self.cursor.known.insert(shape.id) {
            out.push(event(host_event::Event::CursorShape(shape.into())));
        }
        if self.cursor.current != Some(shape.id) {
            self.cursor.current = Some(shape.id);
            out.push(self.cursor_set());
        }
    }

    fn cursor_position(&mut self, now_us: u64, position: CursorPosition, out: &mut Vec<MediaCommand>) {
        if position.visible != self.cursor.visible {
            self.cursor.visible = position.visible;
            if self.cursor.current.is_some() {
                out.push(self.cursor_set());
            }
        }
        let Ok(display) = u16::try_from(position.display) else {
            return;
        };
        let datagram = CursorDatagram {
            display,
            x: position.x,
            y: position.y,
            applied_input_seq: self.applied_input_seq,
        };
        self.pace(now_us, PacerEvent::Urgent(HostPayload::Cursor(datagram)), out);
    }

    fn cursor_set(&self) -> MediaCommand {
        event(host_event::Event::CursorSet(CursorSet {
            id: self.cursor.current.unwrap_or_default(),
            visible: self.cursor.visible,
        }))
    }

    fn datagram(&mut self, now_us: u64, datagram: ViewerDatagram, out: &mut Vec<MediaCommand>) {
        match datagram {
            ViewerDatagram::Feedback(feedback) => {
                self.acked_ltr = (feedback.acked_ltr_frame != 0).then_some(feedback.acked_ltr_frame);
                self.rate(now_us, RateEvent::Feedback(feedback), out);
            }
            ViewerDatagram::Nack(nack) => self.pace(now_us, PacerEvent::Nack(nack), out),
            ViewerDatagram::TimeRequest(request) => {
                let reply = time_reply(request, now_us);
                self.pace(now_us, PacerEvent::Urgent(HostPayload::TimeReply(reply)), out);
            }
            ViewerDatagram::Pointer(_) => {}
        }
    }

    fn audio(&mut self, now_us: u64, capture_us: u64, payload: Bytes, out: &mut Vec<MediaCommand>) {
        if !self.audio {
            return;
        }
        let packet = AudioPacket {
            flags: 0,
            audio_seq: self.audio_seq,
            capture_us,
            payload,
        };
        self.audio_seq = self.audio_seq.wrapping_add(1);
        self.pace(now_us, PacerEvent::Urgent(HostPayload::Audio(packet)), out);
    }

    fn tick(&mut self, now_us: u64, stats: TransportStats, out: &mut Vec<MediaCommand>) {
        if stats.srtt_us != self.srtt_us {
            self.srtt_us = stats.srtt_us;
            self.pace(
                now_us,
                PacerEvent::Rtt {
                    srtt_us: stats.srtt_us,
                },
                out,
            );
            self.rate(
                now_us,
                RateEvent::Rtt {
                    srtt_us: stats.srtt_us,
                },
                out,
            );
        }
        if now_us >= self.stats_at_us {
            self.stats_at_us = now_us + STATS_US;
            self.rate(
                now_us,
                RateEvent::TransportLoss {
                    lost_bytes_total: stats.lost_bytes_total,
                },
                out,
            );
        }
        self.rate(now_us, RateEvent::Tick, out);
        self.pace(
            now_us,
            PacerEvent::Tick {
                send_buffer_space: stats.send_buffer_space,
            },
            out,
        );
        if let Some(refine) = self.refine.as_mut()
            && !refine.capturing
            && !refine.grid.is_empty()
            && now_us >= refine.captured_us + STILL_US
        {
            refine.capturing = true;
            out.push(MediaCommand::Stream(StreamCall::CaptureTiles(refine.grid.take())));
        }
    }

    fn pace(&mut self, now_us: u64, event: PacerEvent, out: &mut Vec<MediaCommand>) {
        let mut actions = Vec::new();
        self.pacer.handle(now_us, event, &mut actions);
        for action in actions {
            match action {
                PacerAction::Send { tseq, datagram } => {
                    let bytes = datagram.len();
                    out.push(MediaCommand::Datagram(datagram));
                    self.rate(now_us, RateEvent::Sent { tseq, bytes }, out);
                }
                PacerAction::HoldEncoding(on) => out.push(MediaCommand::Stream(StreamCall::HoldEncoding(on))),
                PacerAction::Keyframe => out.push(MediaCommand::Stream(self.recovery())),
            }
        }
    }

    fn recovery(&self) -> StreamCall {
        match self.acked_ltr {
            Some(frame) if self.epoch.is_some_and(|info| info.ltr) => StreamCall::ReferenceLtr(frame),
            _ => StreamCall::RequestKeyframe,
        }
    }

    fn rate(&mut self, now_us: u64, event: RateEvent, out: &mut Vec<MediaCommand>) {
        let mut actions = Vec::new();
        self.rate.handle(now_us, event, &mut actions);
        for action in actions {
            match action {
                RateAction::SetBitrate(bps) => {
                    self.pace(now_us, PacerEvent::SetBitrate(bps), out);
                    out.push(MediaCommand::Stream(StreamCall::SetBitrate(bps)));
                    out.push(MediaCommand::CongestionTarget(bps));
                    out.push(MediaCommand::Host(HostSignal::Bitrate(bps)));
                }
                RateAction::SetFps(fps) => out.push(MediaCommand::Stream(StreamCall::SetFps(fps))),
                RateAction::SetScale(scale) => out.push(MediaCommand::Host(HostSignal::Rescale(scale))),
                RateAction::SetFec(on) => self.pace(now_us, PacerEvent::SetFec(on), out),
                RateAction::Settled(bps) => out.push(MediaCommand::Event(HostEvent {
                    event: Some(host_event::Event::BitrateSettled(wire::BitrateSettled { bps })),
                })),
            }
        }
    }

    fn report_first_frame(&mut self, out: &mut Vec<MediaCommand>) {
        if self.first_queued
            && !self.first_reported
            && self.pacer.next_deadline().is_none()
            && let Some(info) = self.epoch
        {
            self.first_reported = true;
            out.push(MediaCommand::Host(HostSignal::FirstFrameSent(info.epoch)));
        }
    }
}

impl StateMachine for MediaMachine {
    type Event = MediaSignal;
    type Action = MediaCommand;

    fn handle(&mut self, now_us: u64, signal: MediaSignal, out: &mut Vec<MediaCommand>) {
        match signal {
            MediaSignal::Epoch(info) => self.begin(now_us, info, out),
            MediaSignal::KeyframeRequest => self.pace(now_us, PacerEvent::KeyframeRequest, out),
            MediaSignal::ViewerReport(decode_backlog_max) => {
                self.rate(now_us, RateEvent::ViewerReport { decode_backlog_max }, out);
            }
            MediaSignal::DataSaver(on) => self.rate(now_us, RateEvent::DataSaver(on), out),
            MediaSignal::Frame(frame) => self.frame(now_us, frame, out),
            MediaSignal::Dirty { epoch, frame, rects } => self.dirty(now_us, epoch, frame, rects, out),
            MediaSignal::CursorShape(shape) => self.cursor_shape(&shape, out),
            MediaSignal::CursorPosition(position) => self.cursor_position(now_us, position, out),
            MediaSignal::Tiles { epoch, frame, tiles } => self.tiles(epoch, frame, tiles, out),
            MediaSignal::Datagram(datagram) => self.datagram(now_us, datagram, out),
            MediaSignal::Audio { capture_us, payload } => self.audio(now_us, capture_us, payload, out),
            MediaSignal::InputApplied(seq) => self.applied_input_seq = seq,
            MediaSignal::Tick(stats) => self.tick(now_us, stats, out),
        }
        self.report_first_frame(out);
    }

    fn next_deadline(&self) -> Option<u64> {
        let still = self
            .refine
            .as_ref()
            .filter(|refine| !refine.capturing && !refine.grid.is_empty())
            .map(|refine| refine.captured_us + STILL_US);
        [
            self.pacer.next_deadline(),
            self.rate.next_deadline(),
            still,
            Some(self.stats_at_us),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

const fn event(event: host_event::Event) -> MediaCommand {
    MediaCommand::Event(HostEvent { event: Some(event) })
}

#[cfg(test)]
mod tests {
    use openremote_media::Point;
    use openremote_proto::datagram::{Feedback, HostDatagram, TimeRequest};
    use openremote_testkit::{FakeClock, Harness};

    use super::*;

    const FULL: Size = Size::new(1_920, 1_080);

    fn config() -> MediaConfig {
        MediaConfig {
            max_datagram_size: 1_200,
            fec: false,
            audio: true,
            data_saver: false,
            start_bps: 10_000_000,
            input_seq: 0,
        }
    }

    fn machine(config: MediaConfig) -> Harness<MediaMachine> {
        Harness::new(MediaMachine::new(config), FakeClock::starting_at(0), |_| {
            MediaSignal::Tick(TransportStats {
                send_buffer_space: 1 << 24,
                srtt_us: 20_000,
                lost_bytes_total: 0,
            })
        })
    }

    fn info(ltr: bool, refine: bool) -> EpochInfo {
        EpochInfo {
            epoch: 1,
            full_size: FULL,
            max_fps: 60,
            ltr,
            refine,
        }
    }

    fn frame(epoch: u16, frame: u32, keyframe: bool) -> EncodedFrame {
        EncodedFrame {
            epoch,
            frame,
            keyframe,
            ltr: false,
            capture_us: 0,
            ready_us: 0,
            data: Bytes::from(vec![7; 5_000]),
        }
    }

    fn run(media: &mut Harness<MediaMachine>, by_ms: u64) -> Vec<MediaCommand> {
        media
            .advance(std::time::Duration::from_millis(by_ms))
            .into_iter()
            .map(|(_, command)| command)
            .collect()
    }

    fn datagrams(out: &[MediaCommand]) -> Vec<HostPayload> {
        out.iter()
            .filter_map(|command| match command {
                MediaCommand::Datagram(bytes) => HostDatagram::parse(bytes.clone())
                    .ok()
                    .map(|datagram| datagram.payload),
                _ => None,
            })
            .collect()
    }

    fn events(out: &[MediaCommand]) -> Vec<host_event::Event> {
        out.iter()
            .filter_map(|command| match command {
                MediaCommand::Event(HostEvent { event: Some(event) }) => Some(event.clone()),
                _ => None,
            })
            .collect()
    }

    fn shape(id: u64) -> CursorShape {
        CursorShape {
            id,
            png: Bytes::from_static(b"png"),
            hotspot: Point { x: 1, y: 1 },
            scale_milli: 2_000,
        }
    }

    fn position(visible: bool) -> CursorPosition {
        CursorPosition {
            display: 1,
            x: 10,
            y: 20,
            visible,
        }
    }

    fn set(id: u64, visible: bool) -> host_event::Event {
        host_event::Event::CursorSet(CursorSet { id, visible })
    }

    fn feedback(acked_ltr_frame: u32) -> MediaSignal {
        MediaSignal::Datagram(ViewerDatagram::Feedback(Feedback {
            base_tseq: 0,
            base_arrival_us: 0,
            arrivals: Vec::new(),
            highest_decodable_frame: 0,
            acked_ltr_frame,
        }))
    }

    fn first_frames(out: &[MediaCommand]) -> usize {
        out.iter()
            .filter(|command| matches!(command, MediaCommand::Host(HostSignal::FirstFrameSent(1))))
            .count()
    }

    #[test]
    fn a_keyframe_leaves_as_fragments_and_the_first_frame_is_reported_once_it_has_drained() {
        let mut media = machine(config());
        media.feed(MediaSignal::Epoch(info(false, false)));
        let mut out = media.feed(MediaSignal::Frame(frame(1, 0, true)));
        assert_eq!(first_frames(&out), 0);
        out.extend(run(&mut media, 100));
        let fragments: Vec<_> = datagrams(&out)
            .into_iter()
            .filter_map(|payload| match payload {
                HostPayload::Video(fragment) => Some(fragment.header),
                _ => None,
            })
            .collect();
        assert!(fragments.len() > 1);
        assert!(
            fragments
                .iter()
                .all(|header| header.epoch == 1 && header.flags.contains(FrameFlags::KEYFRAME))
        );
        assert_eq!(usize::from(fragments[0].count), fragments.len());
        assert_eq!(first_frames(&out), 1);
        media.feed(MediaSignal::Frame(frame(1, 1, false)));
        assert_eq!(first_frames(&run(&mut media, 100)), 0);
    }

    #[test]
    fn a_new_bitrate_moves_the_encoder_the_congestion_window_and_the_session_together() {
        let mut media = machine(config());
        media.feed(MediaSignal::Epoch(info(false, false)));
        let out = media.feed(MediaSignal::DataSaver(true));
        for expected in [
            MediaCommand::Stream(StreamCall::SetBitrate(5_000_000)),
            MediaCommand::CongestionTarget(5_000_000),
            MediaCommand::Host(HostSignal::Bitrate(5_000_000)),
        ] {
            assert!(out.contains(&expected), "{expected:?} missing from {out:?}");
        }
    }

    #[test]
    fn the_settled_bitrate_is_told_to_the_viewer_after_ten_seconds() {
        let mut media = machine(config());
        media.feed(MediaSignal::Epoch(info(false, false)));
        let out = run(&mut media, 10_200);
        let settled: Vec<host_event::Event> = events(&out)
            .into_iter()
            .filter(|event| matches!(event, host_event::Event::BitrateSettled(_)))
            .collect();
        assert_eq!(
            settled,
            [host_event::Event::BitrateSettled(wire::BitrateSettled {
                bps: 10_000_000
            })]
        );
    }

    #[test]
    fn frames_of_another_epoch_are_dropped() {
        let mut media = machine(config());
        media.feed(MediaSignal::Epoch(info(false, false)));
        media.feed(MediaSignal::Frame(frame(2, 0, true)));
        assert_eq!(datagrams(&run(&mut media, 100)), []);
    }

    #[test]
    fn cursor_shapes_are_sent_once_per_id_and_set_when_shape_or_visibility_changes() {
        let mut media = machine(config());
        let cases = [
            (
                shape(7),
                vec![host_event::Event::CursorShape((&shape(7)).into()), set(7, false)],
            ),
            (shape(7), vec![]),
            (
                shape(8),
                vec![host_event::Event::CursorShape((&shape(8)).into()), set(8, false)],
            ),
            (shape(7), vec![set(7, false)]),
        ];
        for (shape, expected) in cases {
            assert_eq!(events(&media.feed(MediaSignal::CursorShape(shape))), expected);
        }
        assert_eq!(
            events(&media.feed(MediaSignal::CursorPosition(position(true)))),
            [set(7, true)]
        );
        assert_eq!(
            events(&media.feed(MediaSignal::CursorPosition(position(true)))),
            []
        );
    }

    #[test]
    fn cursor_datagrams_carry_the_newest_applied_input_seq() {
        let mut media = machine(MediaConfig {
            input_seq: 41,
            ..config()
        });
        media.feed(MediaSignal::CursorPosition(position(true)));
        media.feed(MediaSignal::InputApplied(42));
        media.feed(MediaSignal::CursorPosition(position(true)));
        let seqs: Vec<u32> = datagrams(&run(&mut media, 10))
            .into_iter()
            .filter_map(|payload| match payload {
                HostPayload::Cursor(cursor) => Some(cursor.applied_input_seq),
                _ => None,
            })
            .collect();
        assert_eq!(seqs, [41, 42]);
    }

    #[test]
    fn refine_captures_tiles_after_150_ms_still_and_resets_on_motion() {
        let mut media = machine(config());
        media.feed(MediaSignal::Epoch(info(false, true)));
        let capture = |out: &[MediaCommand]| {
            out.iter().find_map(|command| match command {
                MediaCommand::Stream(StreamCall::CaptureTiles(rects)) => Some(rects.clone()),
                _ => None,
            })
        };
        assert!(capture(&run(&mut media, 149)).is_none());
        let whole = capture(&run(&mut media, 1)).expect("the whole first frame");
        assert_eq!(
            whole
                .iter()
                .map(|rect| u64::from(rect.w) * u64::from(rect.h))
                .sum::<u64>(),
            1_920 * 1_080
        );
        let tile = RefineTile {
            rect: whole[0],
            qoi: Bytes::from_static(b"qoif"),
        };
        let out = media.feed(MediaSignal::Tiles {
            epoch: 1,
            frame: 3,
            tiles: vec![tile],
        });
        assert!(matches!(
            out.as_slice(),
            [MediaCommand::Refine(RefineOp::Send { header, tiles })] if header.frame == 3 && tiles.len() == 1
        ));
        let dirty = Rect {
            x: 0,
            y: 0,
            w: 64,
            h: 64,
        };
        let out = media.feed(MediaSignal::Dirty {
            epoch: 1,
            frame: 4,
            rects: vec![dirty],
        });
        assert_eq!(out[0], MediaCommand::Refine(RefineOp::Reset));
        assert!(matches!(&events(&out)[..], [host_event::Event::FrameDirty(dirty)] if dirty.frame == 4));
        assert!(capture(&run(&mut media, 149)).is_none());
        assert_eq!(
            capture(&run(&mut media, 1)),
            Some(vec![Rect {
                w: 256,
                h: 256,
                ..dirty
            }])
        );
    }

    #[test]
    fn without_refine_dirty_regions_are_not_announced() {
        let mut media = machine(config());
        media.feed(MediaSignal::Epoch(info(false, false)));
        let out = media.feed(MediaSignal::Dirty {
            epoch: 1,
            frame: 1,
            rects: vec![Rect {
                x: 0,
                y: 0,
                w: 8,
                h: 8,
            }],
        });
        assert_eq!(out, []);
    }

    #[test]
    fn recovery_references_the_acknowledged_long_term_frame_when_the_epoch_has_one() {
        let cases = [
            (true, 12, StreamCall::ReferenceLtr(12)),
            (true, 0, StreamCall::RequestKeyframe),
            (false, 12, StreamCall::RequestKeyframe),
        ];
        for (ltr, acked, expected) in cases {
            let mut media = machine(config());
            media.feed(MediaSignal::Epoch(info(ltr, false)));
            media.feed(feedback(acked));
            let out = media.feed(MediaSignal::KeyframeRequest);
            assert!(out.contains(&MediaCommand::Stream(expected.clone())), "{out:?}");
        }
    }

    #[test]
    fn audio_packets_count_up_and_are_dropped_without_the_feature() {
        let mut media = machine(config());
        for capture_us in [10, 20] {
            media.feed(MediaSignal::Audio {
                capture_us,
                payload: Bytes::from_static(b"opus"),
            });
        }
        let seqs: Vec<(u32, u64)> = datagrams(&run(&mut media, 10))
            .into_iter()
            .filter_map(|payload| match payload {
                HostPayload::Audio(packet) => Some((packet.audio_seq, packet.capture_us)),
                _ => None,
            })
            .collect();
        assert_eq!(seqs, [(0, 10), (1, 20)]);
        let mut silent = machine(MediaConfig {
            audio: false,
            ..config()
        });
        silent.feed(MediaSignal::Audio {
            capture_us: 10,
            payload: Bytes::from_static(b"opus"),
        });
        assert_eq!(datagrams(&run(&mut silent, 10)), []);
    }

    #[test]
    fn time_requests_are_answered_with_a_time_reply() {
        let mut media = machine(config());
        media.feed(MediaSignal::Datagram(ViewerDatagram::TimeRequest(TimeRequest {
            t1: 5,
        })));
        let replies: Vec<u64> = datagrams(&run(&mut media, 10))
            .into_iter()
            .filter_map(|payload| match payload {
                HostPayload::TimeReply(reply) => Some(reply.t1),
                _ => None,
            })
            .collect();
        assert_eq!(replies, [5]);
    }
}
