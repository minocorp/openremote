mod refine;

use openremote_media::{ColorSpace, EncodedFrame, PresentStats, Rect, RefineTile, Size, StreamParams};
use openremote_proto::datagram::{
    AudioPacket, CursorPosition, FrameFlags, HostDatagram, HostPayload, ViewerDatagram,
};
use openremote_proto::{StateMachine, WireEnum, wire};
use openremote_tailnet::Route;
use openremote_transport::{
    ReceivedFrame, Receiver, ReceiverAction, ReceiverEvent, TimeSync, TimeSyncAction, TimeSyncEvent,
};

use self::refine::RefineFilter;
use crate::stats::{Meter, StatsSample};

const REPORT_INTERVAL_US: u64 = 1_000_000;
const INITIAL_SRTT_US: u64 = 30_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PresentCommand {
    Configure(StreamParams),
    Frame(EncodedFrame),
    Refine(RefineTile),
    Invalidate(Vec<Rect>),
    Resize { size: Size, scale_milli: u32 },
    Report,
    Thumbnail,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PresentReport {
    pub(crate) stats: PresentStats,
    pub(crate) backlog_max: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PlaybackEvent {
    Datagram(HostDatagram),
    StreamStarted(wire::StreamStarted),
    FrameDirty(wire::FrameDirty),
    Refine {
        epoch: u32,
        frame: u32,
        tile: wire::RefineTile,
    },
    Rtt {
        srtt_us: u64,
    },
    Presented(PresentReport),
    Path(Route),
    SurfaceAttached,
    KeyframeWanted,
    Tick,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PlaybackAction {
    Present(PresentCommand),
    Datagram(ViewerDatagram),
    Control(wire::client_message::Msg),
    Audio(AudioPacket),
    Cursor(CursorPosition),
    Stats(StatsSample),
    MeasureRtt,
}

#[derive(Debug)]
pub(crate) struct Playback {
    receiver: Receiver,
    time: TimeSync,
    refine: RefineFilter,
    audio: bool,
    epoch: Option<u32>,
    params: Option<StreamParams>,
    report_due_us: Option<u64>,
    presented: PresentReport,
    meter: Meter,
    path: Option<Route>,
    srtt_us: u64,
}

impl Playback {
    pub(crate) fn new(audio: bool) -> Self {
        Self {
            receiver: Receiver::new(INITIAL_SRTT_US),
            time: TimeSync::new(),
            refine: RefineFilter::default(),
            audio,
            epoch: None,
            params: None,
            report_due_us: None,
            presented: PresentReport::default(),
            meter: Meter::default(),
            path: None,
            srtt_us: INITIAL_SRTT_US,
        }
    }

    #[cfg(test)]
    pub(crate) fn params(&self) -> Option<StreamParams> {
        self.params
    }

    fn datagram(&mut self, now_us: u64, datagram: HostDatagram, out: &mut Vec<PlaybackAction>) {
        self.meter.datagram(datagram.tseq, datagram.payload.encoded_len());
        match &datagram.payload {
            HostPayload::Audio(packet) if self.audio => out.push(PlaybackAction::Audio(packet.clone())),
            HostPayload::Cursor(position) => out.push(PlaybackAction::Cursor(*position)),
            HostPayload::TimeReply(reply) => self.time_sync(now_us, TimeSyncEvent::Reply(*reply), out),
            HostPayload::Audio(_) | HostPayload::Video(_) | HostPayload::Parity(_) => {}
        }
        self.receive(now_us, ReceiverEvent::Datagram(datagram), out);
    }

    fn stream_started(&mut self, now_us: u64, started: &wire::StreamStarted, out: &mut Vec<PlaybackAction>) {
        let size = started.pixel_size.map_or_default(Size::from);
        self.epoch = Some(started.epoch);
        self.refine.reset(started.epoch, size);
        self.params = stream_params(started);
        if let Some(params) = self.params {
            out.push(PlaybackAction::Present(PresentCommand::Configure(params)));
        }
        self.receive(
            now_us,
            ReceiverEvent::StreamStarted {
                epoch: wire_epoch(started.epoch),
            },
            out,
        );
        self.report_due_us.get_or_insert(now_us + REPORT_INTERVAL_US);
        self.time_sync(now_us, TimeSyncEvent::Tick, out);
    }

    fn frame_dirty(&mut self, dirty: &wire::FrameDirty, out: &mut Vec<PlaybackAction>) {
        let rects: Vec<Rect> = dirty.rects.iter().copied().map(Rect::from).collect();
        if self.refine.dirty(dirty.epoch, dirty.frame, &rects) {
            out.push(PlaybackAction::Present(PresentCommand::Invalidate(rects)));
        }
    }

    fn refine_tile(&self, epoch: u32, frame: u32, tile: wire::RefineTile, out: &mut Vec<PlaybackAction>) {
        if let Ok(tile) = RefineTile::try_from(tile)
            && self.refine.accepts(epoch, frame, tile.rect)
        {
            out.push(PlaybackAction::Present(PresentCommand::Refine(tile)));
        }
    }

    fn surface_attached(&mut self, now_us: u64, out: &mut Vec<PlaybackAction>) {
        let Some(params) = self.params else {
            return;
        };
        out.push(PlaybackAction::Present(PresentCommand::Configure(params)));
        self.receive(now_us, ReceiverEvent::KeyframeWanted, out);
    }

    fn tick(&mut self, now_us: u64, out: &mut Vec<PlaybackAction>) {
        if self.receiver.next_deadline().is_some_and(|due| due <= now_us) {
            self.receive(now_us, ReceiverEvent::Tick, out);
        }
        if self.epoch.is_some() && self.time.next_deadline().is_some_and(|due| due <= now_us) {
            self.time_sync(now_us, TimeSyncEvent::Tick, out);
        }
        if let Some(due) = self.report_due_us.filter(|&due| due <= now_us) {
            self.report_due_us = Some(due + REPORT_INTERVAL_US);
            self.report(now_us, out);
        }
    }

    fn report(&mut self, now_us: u64, out: &mut Vec<PlaybackAction>) {
        let stats = self.presented.stats;
        out.push(PlaybackAction::Control(wire::client_message::Msg::ViewerReport(
            wire::ViewerReport {
                decode_us_p50: stats.decode_us_p50,
                present_us_p50: stats.present_us_p50,
                frames_shown: stats.frames_shown,
                frames_superseded: stats.frames_superseded,
                decode_backlog_max: stats.decode_backlog_max.max(self.presented.backlog_max),
            },
        )));
        let mut sample = self.meter.sample(now_us, REPORT_INTERVAL_US);
        sample.rtt_us = self.srtt_us;
        sample.path = self.path;
        if let Some(latency) = &mut sample.latency {
            latency.decode_us = u64::from(stats.decode_us_p50);
            latency.present_us = u64::from(stats.present_us_p50);
        }
        out.push(PlaybackAction::Stats(sample));
        out.push(PlaybackAction::MeasureRtt);
        out.push(PlaybackAction::Present(PresentCommand::Report));
    }

    fn receive(&mut self, now_us: u64, event: ReceiverEvent, out: &mut Vec<PlaybackAction>) {
        let mut actions = Vec::new();
        self.receiver.handle(now_us, event, &mut actions);
        for action in actions {
            match action {
                ReceiverAction::Frame(frame) => self.frame(now_us, frame, out),
                ReceiverAction::Send(datagram) => out.push(PlaybackAction::Datagram(datagram)),
                ReceiverAction::RequestKeyframe { last_good_frame, .. } => {
                    out.push(PlaybackAction::Control(
                        wire::client_message::Msg::KeyframeRequest(wire::KeyframeRequest {
                            epoch: self.epoch.unwrap_or_default(),
                            last_good_frame,
                        }),
                    ));
                }
            }
        }
    }

    fn frame(&mut self, now_us: u64, frame: ReceivedFrame, out: &mut Vec<PlaybackAction>) {
        let captured = frame
            .timing
            .and_then(|timing| Some((self.time.host_to_local(timing.capture_us)?, timing.host_us)));
        self.meter.frame(captured.map(|(local_capture_us, host_us)| {
            let host_us = u64::from(host_us);
            (
                host_us,
                now_us.saturating_sub(local_capture_us).saturating_sub(host_us),
            )
        }));
        out.push(PlaybackAction::Present(PresentCommand::Frame(EncodedFrame {
            epoch: frame.epoch,
            frame: frame.frame,
            keyframe: frame.flags.contains(FrameFlags::KEYFRAME),
            ltr: frame.flags.contains(FrameFlags::LTR),
            capture_us: captured.map_or_else(
                || frame.timing.map_or(0, |timing| timing.capture_us),
                |(local, _)| local,
            ),
            ready_us: now_us,
            data: frame.data,
        })));
    }

    fn time_sync(&mut self, now_us: u64, event: TimeSyncEvent, out: &mut Vec<PlaybackAction>) {
        let mut actions = Vec::new();
        self.time.handle(now_us, event, &mut actions);
        out.extend(actions.into_iter().map(|TimeSyncAction::Send(request)| {
            PlaybackAction::Datagram(ViewerDatagram::TimeRequest(request))
        }));
    }
}

impl StateMachine for Playback {
    type Event = PlaybackEvent;
    type Action = PlaybackAction;

    fn handle(&mut self, now_us: u64, event: PlaybackEvent, out: &mut Vec<PlaybackAction>) {
        match event {
            PlaybackEvent::Datagram(datagram) => self.datagram(now_us, datagram, out),
            PlaybackEvent::StreamStarted(started) => self.stream_started(now_us, &started, out),
            PlaybackEvent::FrameDirty(dirty) => self.frame_dirty(&dirty, out),
            PlaybackEvent::Refine { epoch, frame, tile } => self.refine_tile(epoch, frame, tile, out),
            PlaybackEvent::Rtt { srtt_us } => {
                self.srtt_us = srtt_us;
                self.receive(now_us, ReceiverEvent::Rtt { srtt_us }, out);
            }
            PlaybackEvent::Presented(report) => self.presented = report,
            PlaybackEvent::Path(route) => self.path = Some(route),
            PlaybackEvent::SurfaceAttached => self.surface_attached(now_us, out),
            PlaybackEvent::KeyframeWanted => self.receive(now_us, ReceiverEvent::KeyframeWanted, out),
            PlaybackEvent::Tick => self.tick(now_us, out),
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        let time = self.epoch.and(self.time.next_deadline());
        [self.receiver.next_deadline(), time, self.report_due_us]
            .into_iter()
            .flatten()
            .min()
    }
}

pub(crate) fn wire_epoch(epoch: u32) -> u16 {
    u16::try_from(epoch & 0xffff).unwrap_or_default()
}

fn stream_params(started: &wire::StreamStarted) -> Option<StreamParams> {
    Some(StreamParams {
        codec: WireEnum::from_wire(started.codec).ok()?,
        chroma: WireEnum::from_wire(started.chroma).ok()?,
        bit_depth: u8::try_from(started.bit_depth).ok()?,
        pixel_size: started.pixel_size?.into(),
        fps: started.max_fps,
        color: ColorSpace::from_wire(started.color).unwrap_or(ColorSpace::Srgb),
        ltr: started.recovery == wire::Recovery::Ltr as i32,
    })
}

#[cfg(test)]
mod tests;
