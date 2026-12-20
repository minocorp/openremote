use std::collections::VecDeque;

use bytes::Bytes;
use openremote_proto::StateMachine;
use openremote_proto::datagram::{FrameFlags, HostDatagram, HostPayload, Nack, VideoFragment};

use crate::fragment::{self, OutgoingFrame};

const PACE_TENTHS: u64 = 25;
const FIRST_KEYFRAME_PACE_TENTHS: u64 = 40;
const RETRANSMIT_CACHE_US: u64 = 250_000;
const KEYFRAME_REQUEST_GAP_US: u64 = 50_000;
const BLOCKED_RETRY_US: u64 = 1_000;
const CATCH_UP_US: u64 = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacerConfig {
    pub max_datagram_size: usize,
    pub target_bps: u32,
    pub srtt_us: u64,
    pub fec: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PacerEvent {
    Frame(OutgoingFrame),
    Urgent(HostPayload),
    Nack(Nack),
    KeyframeRequest,
    SetBitrate(u32),
    SetFec(bool),
    Rtt { srtt_us: u64 },
    Tick { send_buffer_space: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PacerAction {
    Send { tseq: u32, datagram: Bytes },
    HoldEncoding(bool),
    Keyframe,
}

#[derive(Debug)]
pub struct Pacer {
    max_datagram_size: usize,
    target_bps: u32,
    srtt_us: u64,
    fec: bool,
    next_tseq: u32,
    urgent: VecDeque<HostPayload>,
    sending: VecDeque<HostPayload>,
    pace_tenths: u64,
    waiting: VecDeque<OutgoingFrame>,
    boosted_epoch: Option<u16>,
    next_send_us: u64,
    blocked_until_us: Option<u64>,
    holding: bool,
    last_keyframe_request_us: Option<u64>,
    cache: RetransmitCache,
}

impl Pacer {
    pub fn new(config: PacerConfig) -> Self {
        Self {
            max_datagram_size: config.max_datagram_size,
            target_bps: config.target_bps,
            srtt_us: config.srtt_us,
            fec: config.fec,
            next_tseq: 0,
            urgent: VecDeque::new(),
            sending: VecDeque::new(),
            pace_tenths: PACE_TENTHS,
            waiting: VecDeque::new(),
            boosted_epoch: None,
            next_send_us: 0,
            blocked_until_us: None,
            holding: false,
            last_keyframe_request_us: None,
            cache: RetransmitCache::default(),
        }
    }

    fn send(&mut self, now_us: u64, send_buffer_space: usize, out: &mut Vec<PacerAction>) {
        self.blocked_until_us = None;
        let mut budget = send_buffer_space;
        let mut slot_us = self.next_send_us.max(now_us.saturating_sub(CATCH_UP_US));
        while slot_us <= now_us {
            let Some(len) = self
                .urgent
                .front()
                .or(self.sending.front())
                .map(HostPayload::encoded_len)
            else {
                break;
            };
            if len > budget {
                self.blocked_until_us = Some(now_us + BLOCKED_RETRY_US);
                break;
            }
            let Some(payload) = self.urgent.pop_front().or_else(|| self.sending.pop_front()) else {
                break;
            };
            budget -= len;
            slot_us += self.interval_us(len);
            self.emit(now_us, payload, out);
            self.start_next_frame();
        }
        self.next_send_us = slot_us;
    }

    fn interval_us(&self, len: usize) -> u64 {
        let bits = u64::try_from(len)
            .unwrap_or(u64::MAX)
            .saturating_mul(8 * 10 * 1_000_000);
        bits / (u64::from(self.target_bps.max(1)) * self.pace_tenths)
    }

    fn emit(&mut self, now_us: u64, mut payload: HostPayload, out: &mut Vec<PacerAction>) {
        match &mut payload {
            HostPayload::Video(fragment) if !fragment.header.flags.contains(FrameFlags::RETRANSMIT) => {
                if let Some(timing) = &mut fragment.timing {
                    timing.host_us =
                        u32::try_from(now_us.saturating_sub(timing.capture_us)).unwrap_or(u32::MAX);
                }
                self.cache.store(now_us, fragment);
            }
            HostPayload::TimeReply(reply) => reply.t3 = now_us,
            _ => {}
        }
        let tseq = self.next_tseq;
        self.next_tseq = self.next_tseq.wrapping_add(1);
        out.push(PacerAction::Send {
            tseq,
            datagram: HostDatagram { tseq, payload }.encode(),
        });
    }

    fn start_next_frame(&mut self) {
        if !self.sending.is_empty() {
            return;
        }
        while let Some(frame) = self.waiting.pop_front() {
            let Some(fragments) = fragment::split(&frame, self.max_datagram_size) else {
                continue;
            };
            let boost = frame.flags.contains(FrameFlags::KEYFRAME) && self.boosted_epoch != Some(frame.epoch);
            if boost {
                self.boosted_epoch = Some(frame.epoch);
            }
            self.pace_tenths = if boost {
                FIRST_KEYFRAME_PACE_TENTHS
            } else {
                PACE_TENTHS
            };
            let parity = if self.fec {
                fragment::parity(&fragments)
            } else {
                Vec::new()
            };
            self.sending.extend(fragments.into_iter().map(HostPayload::Video));
            self.sending.extend(parity.into_iter().map(HostPayload::Parity));
            return;
        }
    }

    fn retransmit(&mut self, now_us: u64, nack: &Nack) {
        for mut fragment in self.cache.lookup(now_us, nack) {
            fragment.header.flags = fragment.header.flags.with(FrameFlags::RETRANSMIT);
            self.urgent.push_back(HostPayload::Video(fragment));
        }
    }

    fn keyframe_request(&mut self, now_us: u64, out: &mut Vec<PacerAction>) {
        let gap_us = self.srtt_us + KEYFRAME_REQUEST_GAP_US;
        if self
            .last_keyframe_request_us
            .is_some_and(|last_us| now_us < last_us + gap_us)
        {
            return;
        }
        self.last_keyframe_request_us = Some(now_us);
        self.waiting.clear();
        self.sending.clear();
        self.urgent
            .retain(|payload| !matches!(payload, HostPayload::Video(_) | HostPayload::Parity(_)));
        out.push(PacerAction::Keyframe);
    }

    fn update_hold(&mut self, out: &mut Vec<PacerAction>) {
        let hold = !self.waiting.is_empty();
        if hold != self.holding {
            self.holding = hold;
            out.push(PacerAction::HoldEncoding(hold));
        }
    }
}

impl StateMachine for Pacer {
    type Event = PacerEvent;
    type Action = PacerAction;

    fn handle(&mut self, now_us: u64, event: PacerEvent, out: &mut Vec<PacerAction>) {
        match event {
            PacerEvent::Frame(frame) => self.waiting.push_back(frame),
            PacerEvent::Urgent(payload) => self.urgent.push_back(payload),
            PacerEvent::Nack(nack) => self.retransmit(now_us, &nack),
            PacerEvent::KeyframeRequest => self.keyframe_request(now_us, out),
            PacerEvent::SetBitrate(bps) => self.target_bps = bps,
            PacerEvent::SetFec(on) => self.fec = on,
            PacerEvent::Rtt { srtt_us } => self.srtt_us = srtt_us,
            PacerEvent::Tick { send_buffer_space } => self.send(now_us, send_buffer_space, out),
        }
        self.start_next_frame();
        self.update_hold(out);
    }

    fn next_deadline(&self) -> Option<u64> {
        if self.urgent.is_empty() && self.sending.is_empty() {
            return None;
        }
        Some(self.blocked_until_us.unwrap_or(self.next_send_us))
    }
}

#[derive(Debug, Default)]
struct RetransmitCache {
    frames: VecDeque<CachedFrame>,
}

#[derive(Debug)]
struct CachedFrame {
    epoch: u16,
    frame: u32,
    sent_us: u64,
    fragments: Vec<Option<VideoFragment>>,
}

impl RetransmitCache {
    fn store(&mut self, now_us: u64, fragment: &VideoFragment) {
        self.expire(now_us);
        let header = fragment.header;
        let same_frame = |cached: &CachedFrame| cached.epoch == header.epoch && cached.frame == header.frame;
        if !self.frames.back().is_some_and(same_frame) {
            self.frames.push_back(CachedFrame {
                epoch: header.epoch,
                frame: header.frame,
                sent_us: now_us,
                fragments: vec![None; usize::from(header.count)],
            });
        }
        if let Some(cached) = self.frames.back_mut() {
            cached.sent_us = now_us;
            if let Some(slot) = cached.fragments.get_mut(usize::from(header.frag)) {
                *slot = Some(fragment.clone());
            }
        }
    }

    fn expire(&mut self, now_us: u64) {
        while self
            .frames
            .front()
            .is_some_and(|cached| cached.sent_us + RETRANSMIT_CACHE_US <= now_us)
        {
            self.frames.pop_front();
        }
    }

    fn lookup(&mut self, now_us: u64, nack: &Nack) -> Vec<VideoFragment> {
        self.expire(now_us);
        let Some(cached) = self
            .frames
            .iter()
            .find(|cached| cached.epoch == nack.epoch && cached.frame == nack.frame)
        else {
            return Vec::new();
        };
        nack.ranges
            .iter()
            .flat_map(|range| {
                let start = usize::from(range.start);
                let end = (start + usize::from(range.len)).min(cached.fragments.len());
                cached.fragments.get(start..end).unwrap_or_default()
            })
            .flatten()
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use openremote_proto::datagram::{AudioPacket, CursorPosition, FragmentRange, TimeReply};

    use super::*;

    const MAX: usize = 1190;
    const TARGET: u32 = 10_000_000;
    const SRTT: u64 = 20_000;
    const UNLIMITED: usize = usize::MAX;

    fn pacer() -> Pacer {
        Pacer::new(PacerConfig {
            max_datagram_size: MAX,
            target_bps: TARGET,
            srtt_us: SRTT,
            fec: false,
        })
    }

    fn frame(epoch: u16, number: u32, flags: FrameFlags, len: usize) -> OutgoingFrame {
        OutgoingFrame {
            epoch,
            frame: number,
            flags,
            capture_us: 0,
            data: Bytes::from(vec![0x42; len]),
        }
    }

    fn fragments(count: usize) -> usize {
        count * fragment::payload_len(MAX)
    }

    struct Wire {
        pacer: Pacer,
        now: u64,
        sent: Vec<(u64, u32, HostDatagram)>,
        other: Vec<PacerAction>,
    }

    impl Wire {
        fn new(pacer: Pacer) -> Self {
            Self {
                pacer,
                now: 0,
                sent: Vec::new(),
                other: Vec::new(),
            }
        }

        fn handle(&mut self, event: PacerEvent) -> &mut Self {
            let mut out = Vec::new();
            self.pacer.handle(self.now, event, &mut out);
            for action in out {
                match action {
                    PacerAction::Send { tseq, datagram } => {
                        let parsed = HostDatagram::parse(datagram).unwrap();
                        assert_eq!(parsed.tseq, tseq);
                        self.sent.push((self.now, tseq, parsed));
                    }
                    other => self.other.push(other),
                }
            }
            self
        }

        fn tick(&mut self, now: u64, space: usize) -> &mut Self {
            self.now = now;
            self.handle(PacerEvent::Tick {
                send_buffer_space: space,
            })
        }

        fn run_until(&mut self, until: u64) -> &mut Self {
            while let Some(deadline) = self.pacer.next_deadline()
                && deadline <= until
            {
                self.tick(deadline.max(self.now), UNLIMITED);
            }
            self
        }

        fn take_sent(&mut self) -> Vec<(u64, u32, HostDatagram)> {
            std::mem::take(&mut self.sent)
        }

        fn take_other(&mut self) -> Vec<PacerAction> {
            std::mem::take(&mut self.other)
        }
    }

    fn video(datagram: &HostDatagram) -> &VideoFragment {
        match &datagram.payload {
            HostPayload::Video(fragment) => fragment,
            other => panic!("expected video, got {other:?}"),
        }
    }

    fn interval(len: usize, target: u64, tenths: u64) -> u64 {
        u64::try_from(len).unwrap() * 8 * 10 * 1_000_000 / (target * tenths)
    }

    fn gaps(sent: &[(u64, u32, HostDatagram)]) -> Vec<(u64, u64)> {
        sent.windows(2)
            .map(|pair| {
                (
                    pair[1].0 - pair[0].0,
                    u64::try_from(pair[0].2.encoded_len()).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn a_frame_leaves_as_numbered_fragments_with_increasing_tseq() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 7, FrameFlags::NONE, 3000)))
            .run_until(1_000_000);
        let sent = wire.take_sent();
        assert_eq!(
            sent.iter().map(|(_, tseq, _)| *tseq).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        for (index, (_, _, datagram)) in sent.iter().enumerate() {
            let fragment = video(datagram);
            assert_eq!(usize::from(fragment.header.frag), index);
            assert_eq!(
                (
                    fragment.header.epoch,
                    fragment.header.frame,
                    fragment.header.count
                ),
                (1, 7, 3)
            );
            assert!(datagram.encoded_len() <= MAX);
        }
        assert_eq!(wire.pacer.next_deadline(), None);
    }

    #[test]
    fn fragments_are_paced_at_two_and_a_half_times_the_target() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(10))))
            .run_until(1_000_000);
        let sent = wire.take_sent();
        assert_eq!(sent.len(), 10);
        for (gap, len) in gaps(&sent) {
            assert_eq!(
                gap,
                interval(usize::try_from(len).unwrap(), u64::from(TARGET), 25)
            );
        }
    }

    #[test]
    fn pacing_follows_bitrate_changes() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::SetBitrate(2 * TARGET));
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(4))))
            .run_until(1_000_000);
        for (gap, len) in gaps(&wire.take_sent()) {
            assert_eq!(
                gap,
                interval(usize::try_from(len).unwrap(), 2 * u64::from(TARGET), 25)
            );
        }
    }

    #[test]
    fn the_first_keyframe_of_each_epoch_is_paced_at_four_times_the_target() {
        let cases = [
            (1, FrameFlags::KEYFRAME, 40),
            (1, FrameFlags::KEYFRAME, 25),
            (1, FrameFlags::NONE, 25),
            (2, FrameFlags::KEYFRAME, 40),
        ];
        let mut wire = Wire::new(pacer());
        for (number, (epoch, flags, tenths)) in (0..).zip(cases) {
            wire.handle(PacerEvent::Frame(frame(epoch, number, flags, fragments(3))))
                .run_until(u64::MAX);
            for (gap, len) in gaps(&wire.take_sent()) {
                assert_eq!(
                    gap,
                    interval(usize::try_from(len).unwrap(), u64::from(TARGET), tenths),
                    "frame {number}"
                );
            }
        }
    }

    #[test]
    fn a_late_tick_catches_up_at_most_two_milliseconds() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(40))))
            .tick(0, UNLIMITED);
        assert_eq!(wire.take_sent().len(), 1);
        wire.tick(10_000, UNLIMITED);
        let burst = wire.take_sent();
        let span: u64 = burst[..burst.len() - 1]
            .iter()
            .map(|(_, _, datagram)| interval(datagram.encoded_len(), u64::from(TARGET), 25))
            .sum();
        assert!(span <= CATCH_UP_US, "{} datagrams over {span} us", burst.len());
        assert_eq!(burst.len(), 6);
    }

    #[test]
    fn urgent_datagrams_jump_ahead_of_queued_video() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(5))))
            .tick(0, UNLIMITED);
        let cursor = CursorPosition {
            display: 1,
            x: 2,
            y: 3,
            applied_input_seq: 4,
        };
        let audio = AudioPacket {
            flags: 0,
            audio_seq: 1,
            capture_us: 0,
            payload: Bytes::from_static(b"opus"),
        };
        wire.handle(PacerEvent::Urgent(HostPayload::Cursor(cursor)));
        wire.handle(PacerEvent::Urgent(HostPayload::Audio(audio.clone())))
            .run_until(u64::MAX);
        let payloads: Vec<HostPayload> = wire
            .take_sent()
            .into_iter()
            .map(|(_, _, datagram)| datagram.payload)
            .collect();
        assert!(matches!(payloads[0], HostPayload::Video(_)));
        assert_eq!(payloads[1], HostPayload::Cursor(cursor));
        assert_eq!(payloads[2], HostPayload::Audio(audio));
        assert_eq!(payloads.len(), 7);
    }

    #[test]
    fn time_replies_are_stamped_with_their_send_time() {
        let mut wire = Wire::new(pacer());
        wire.now = 5_000;
        wire.handle(PacerEvent::Urgent(HostPayload::TimeReply(TimeReply {
            t1: 1,
            t2: 4_000,
            t3: 4_000,
        })));
        wire.tick(6_000, UNLIMITED);
        let sent = wire.take_sent();
        assert_eq!(
            sent[0].2.payload,
            HostPayload::TimeReply(TimeReply {
                t1: 1,
                t2: 4_000,
                t3: 6_000
            })
        );
    }

    #[test]
    fn the_first_fragment_carries_the_time_from_capture_to_send() {
        let mut wire = Wire::new(pacer());
        let mut source = frame(1, 0, FrameFlags::KEYFRAME, 100);
        source.capture_us = 1_000;
        wire.handle(PacerEvent::Frame(source)).tick(4_500, UNLIMITED);
        let sent = wire.take_sent();
        let timing = video(&sent[0].2).timing.unwrap();
        assert_eq!((timing.capture_us, timing.host_us), (1_000, 3_500));
    }

    #[test]
    fn a_second_waiting_frame_holds_encoding_until_it_starts_sending() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(5))))
            .tick(0, UNLIMITED);
        assert_eq!(wire.take_other(), vec![]);
        wire.handle(PacerEvent::Frame(frame(1, 1, FrameFlags::NONE, fragments(5))));
        assert_eq!(wire.take_other(), vec![PacerAction::HoldEncoding(true)]);
        wire.handle(PacerEvent::Frame(frame(1, 2, FrameFlags::NONE, 10)));
        assert_eq!(wire.take_other(), vec![]);
        wire.run_until(u64::MAX);
        assert_eq!(wire.take_other(), vec![PacerAction::HoldEncoding(false)]);
        let frames: Vec<u32> = wire
            .take_sent()
            .iter()
            .map(|(_, _, datagram)| video(datagram).header.frame)
            .collect();
        let mut expected = vec![0; 5];
        expected.extend([1; 5]);
        expected.push(2);
        assert_eq!(frames, expected);
    }

    #[test]
    fn the_send_buffer_is_never_overfilled() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(20))));
        wire.tick(0, 0);
        assert_eq!(wire.take_sent(), Vec::new());
        assert_eq!(wire.pacer.next_deadline(), Some(BLOCKED_RETRY_US));
        wire.tick(10_000, 2_500);
        let sent = wire.take_sent();
        let bytes: usize = sent.iter().map(|(_, _, datagram)| datagram.encoded_len()).sum();
        assert_eq!(sent.len(), 2);
        assert!(bytes <= 2_500);
        assert_eq!(wire.pacer.next_deadline(), Some(10_000 + BLOCKED_RETRY_US));
    }

    #[test]
    fn nacked_fragments_go_first_flagged_as_retransmits_with_new_tseq() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::KEYFRAME, fragments(3))))
            .run_until(u64::MAX);
        let original = wire.take_sent();
        wire.handle(PacerEvent::Frame(frame(1, 1, FrameFlags::NONE, fragments(3))));
        wire.handle(PacerEvent::Nack(Nack {
            epoch: 1,
            frame: 0,
            ranges: vec![FragmentRange { start: 0, len: 2 }],
        }));
        wire.now = 50_000;
        wire.run_until(u64::MAX);
        let sent = wire.take_sent();
        let first = video(&sent[0].2);
        assert_eq!(sent[0].1, 3);
        assert_eq!((first.header.frame, first.header.frag), (0, 0));
        assert_eq!(first.header.flags, FrameFlags::KEYFRAME | FrameFlags::RETRANSMIT);
        assert_eq!(first.timing, video(&original[0].2).timing);
        assert_eq!(first.payload, video(&original[0].2).payload);
        assert_eq!(
            (video(&sent[1].2).header.frame, video(&sent[1].2).header.frag),
            (0, 1)
        );
        assert_eq!(video(&sent[2].2).header.frame, 1);
    }

    #[test]
    fn a_whole_frame_nack_resends_every_cached_fragment_once() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(3))))
            .run_until(u64::MAX);
        wire.take_sent();
        wire.handle(PacerEvent::Nack(Nack {
            epoch: 1,
            frame: 0,
            ranges: vec![FragmentRange {
                start: 0,
                len: u16::MAX,
            }],
        }));
        wire.run_until(u64::MAX);
        assert_eq!(wire.take_sent().len(), 3);
    }

    #[test]
    fn the_retransmit_cache_keeps_fragments_for_250_ms() {
        let nack = Nack {
            epoch: 1,
            frame: 0,
            ranges: vec![FragmentRange { start: 0, len: 1 }],
        };
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, 10)))
            .run_until(u64::MAX);
        wire.take_sent();
        wire.now = 249_999;
        wire.handle(PacerEvent::Nack(nack.clone())).run_until(u64::MAX);
        assert_eq!(wire.take_sent().len(), 1);
        wire.now = 250_000;
        wire.handle(PacerEvent::Nack(nack)).run_until(u64::MAX);
        assert_eq!(wire.take_sent().len(), 0);
    }

    #[test]
    fn nacks_for_unsent_or_unknown_fragments_are_ignored() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(30))))
            .tick(0, UNLIMITED);
        wire.take_sent();
        let unsent = Nack {
            epoch: 1,
            frame: 0,
            ranges: vec![FragmentRange { start: 20, len: 5 }],
        };
        let unknown = Nack {
            epoch: 2,
            frame: 0,
            ranges: vec![FragmentRange { start: 0, len: 1 }],
        };
        wire.handle(PacerEvent::Nack(unsent))
            .handle(PacerEvent::Nack(unknown))
            .run_until(u64::MAX);
        assert!(
            wire.take_sent()
                .iter()
                .all(|(_, _, datagram)| !video(datagram).header.flags.contains(FrameFlags::RETRANSMIT))
        );
    }

    #[test]
    fn a_keyframe_request_drops_queued_video_but_keeps_other_urgent_datagrams() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(5))))
            .tick(0, UNLIMITED);
        wire.handle(PacerEvent::Frame(frame(1, 1, FrameFlags::NONE, fragments(5))));
        wire.handle(PacerEvent::Nack(Nack {
            epoch: 1,
            frame: 0,
            ranges: vec![FragmentRange { start: 0, len: 1 }],
        }));
        let cursor = CursorPosition {
            display: 1,
            x: 0,
            y: 0,
            applied_input_seq: 0,
        };
        wire.handle(PacerEvent::Urgent(HostPayload::Cursor(cursor)));
        wire.take_sent();
        wire.take_other();
        wire.handle(PacerEvent::KeyframeRequest);
        assert_eq!(
            wire.take_other(),
            vec![PacerAction::Keyframe, PacerAction::HoldEncoding(false)]
        );
        wire.run_until(u64::MAX);
        let sent = wire.take_sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].2.payload, HostPayload::Cursor(cursor));
    }

    #[test]
    fn keyframe_requests_are_honoured_at_most_once_per_srtt_plus_50_ms() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::KeyframeRequest);
        wire.now = SRTT + KEYFRAME_REQUEST_GAP_US - 1;
        wire.handle(PacerEvent::KeyframeRequest);
        assert_eq!(wire.take_other(), vec![PacerAction::Keyframe]);
        wire.now = SRTT + KEYFRAME_REQUEST_GAP_US;
        wire.handle(PacerEvent::KeyframeRequest);
        assert_eq!(wire.take_other(), vec![PacerAction::Keyframe]);
        wire.handle(PacerEvent::Rtt { srtt_us: 100_000 });
        wire.now += 100_000;
        wire.handle(PacerEvent::KeyframeRequest);
        assert_eq!(wire.take_other(), vec![]);
    }

    #[test]
    fn parity_follows_the_data_when_fec_is_on() {
        let mut wire = Wire::new(pacer());
        wire.handle(PacerEvent::SetFec(true));
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, fragments(12))))
            .run_until(u64::MAX);
        let kinds: Vec<bool> = wire
            .take_sent()
            .iter()
            .map(|(_, _, datagram)| matches!(datagram.payload, HostPayload::Parity(_)))
            .collect();
        assert_eq!(kinds, [vec![false; 12], vec![true; 2]].concat());
    }

    #[test]
    fn a_frame_that_cannot_be_fragmented_is_skipped() {
        let mut wire = Wire::new(Pacer::new(PacerConfig {
            max_datagram_size: 30,
            target_bps: TARGET,
            srtt_us: SRTT,
            fec: false,
        }));
        wire.handle(PacerEvent::Frame(frame(1, 0, FrameFlags::NONE, 2 * 65_536)));
        wire.handle(PacerEvent::Frame(frame(1, 1, FrameFlags::NONE, 2)))
            .run_until(u64::MAX);
        let sent = wire.take_sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(video(&sent[0].2).header.frame, 1);
    }

    #[test]
    fn an_idle_pacer_has_no_deadline() {
        let mut wire = Wire::new(pacer());
        assert_eq!(wire.pacer.next_deadline(), None);
        wire.handle(PacerEvent::Urgent(HostPayload::TimeReply(TimeReply {
            t1: 0,
            t2: 0,
            t3: 0,
        })));
        assert_eq!(wire.pacer.next_deadline(), Some(0));
        wire.run_until(u64::MAX);
        assert_eq!(wire.pacer.next_deadline(), None);
    }
}
