use std::collections::{BTreeMap, VecDeque};

use bytes::{Bytes, BytesMut};
use openremote_proto::StateMachine;
use openremote_proto::datagram::{
    FragmentHeader, FragmentRange, FrameFlags, FrameTiming, HostDatagram, HostPayload, Nack, ParityFragment,
    VideoFragment, ViewerDatagram,
};

use crate::fec;
use crate::feedback::FeedbackBuilder;
use crate::serial::{epoch_is_newer, tseq_ahead};

const REORDER_DATAGRAMS: u8 = 3;
const REORDER_US: u64 = 2_000;
const MIN_GIVE_UP_US: u64 = 40_000;
const KEYFRAME_REQUEST_GAP_US: u64 = 50_000;
const UNKNOWN_EPOCH_HOLD_US: u64 = 100_000;
const FEEDBACK_INTERVAL_US: u64 = 20_000;
const MAX_FRAME_LEAD: u32 = 256;
const MAX_HELD: usize = 4_096;
const MAX_TSEQ_GAP: u32 = 1_024;
const MAX_NACK_RANGES: usize = 256;
const WHOLE_FRAME: FragmentRange = FragmentRange {
    start: 0,
    len: u16::MAX,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiverEvent {
    Datagram(HostDatagram),
    StreamStarted { epoch: u16 },
    Rtt { srtt_us: u64 },
    KeyframeWanted,
    Tick,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiverAction {
    Frame(ReceivedFrame),
    Send(ViewerDatagram),
    RequestKeyframe { epoch: u16, last_good_frame: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedFrame {
    pub epoch: u16,
    pub frame: u32,
    pub flags: FrameFlags,
    pub timing: Option<FrameTiming>,
    pub data: Bytes,
}

#[derive(Debug)]
pub struct Receiver {
    srtt_us: u64,
    stream: Option<Stream>,
    held: VecDeque<Held>,
    highest_tseq: Option<u32>,
    feedback: FeedbackBuilder,
    feedback_due_us: Option<u64>,
}

impl Receiver {
    pub fn new(srtt_us: u64) -> Self {
        Self {
            srtt_us,
            stream: None,
            held: VecDeque::new(),
            highest_tseq: None,
            feedback: FeedbackBuilder::default(),
            feedback_due_us: None,
        }
    }

    const fn timers(&self) -> Timers {
        Timers {
            srtt_us: self.srtt_us,
        }
    }

    fn on_datagram(&mut self, now_us: u64, datagram: HostDatagram, out: &mut Vec<ReceiverAction>) {
        self.feedback.record(datagram.tseq, now_us);
        self.feedback_due_us.get_or_insert(now_us + FEEDBACK_INTERVAL_US);
        let skipped = self.advance_tseq(datagram.tseq);
        if let Some(stream) = &mut self.stream {
            stream.witness_arrival();
            stream.reveal_tail(skipped, now_us);
        }
        let piece = match datagram.payload {
            HostPayload::Video(fragment) => Piece::Data(fragment),
            HostPayload::Parity(fragment) => Piece::Parity(fragment),
            HostPayload::Audio(_) | HostPayload::Cursor(_) | HostPayload::TimeReply(_) => return,
        };
        self.accept(now_us, piece, out);
    }

    fn advance_tseq(&mut self, tseq: u32) -> u16 {
        let Some(highest) = self.highest_tseq else {
            self.highest_tseq = Some(tseq);
            return 0;
        };
        match tseq_ahead(highest, tseq) {
            Some(ahead) if ahead > 0 => {
                self.highest_tseq = Some(tseq);
                u16::try_from((ahead - 1).min(MAX_TSEQ_GAP)).unwrap_or(u16::MAX)
            }
            _ => 0,
        }
    }

    fn accept(&mut self, now_us: u64, piece: Piece, out: &mut Vec<ReceiverAction>) {
        if !piece.fits_its_frame() {
            return;
        }
        let epoch = piece.header().epoch;
        if let Some(stream) = self.stream.as_mut().filter(|stream| stream.epoch == epoch) {
            stream.insert(now_us, piece, out);
        } else if self
            .stream
            .as_ref()
            .is_none_or(|stream| epoch_is_newer(epoch, stream.epoch))
        {
            self.hold(now_us, piece);
        }
    }

    fn hold(&mut self, now_us: u64, piece: Piece) {
        if self.held.len() == MAX_HELD {
            self.held.pop_front();
        }
        self.held.push_back(Held {
            arrived_us: now_us,
            piece,
        });
    }

    fn start_stream(&mut self, now_us: u64, epoch: u16, out: &mut Vec<ReceiverAction>) {
        if self.stream.as_ref().is_some_and(|stream| stream.epoch == epoch) {
            return;
        }
        let mut stream = Stream::new(epoch, now_us);
        for held in std::mem::take(&mut self.held) {
            let held_epoch = held.piece.header().epoch;
            if held_epoch == epoch {
                stream.insert(now_us, held.piece, out);
            } else if epoch_is_newer(held_epoch, epoch) {
                self.held.push_back(held);
            }
        }
        self.stream = Some(stream);
    }

    fn expire_held(&mut self, now_us: u64) {
        while self
            .held
            .front()
            .is_some_and(|held| held.arrived_us + UNKNOWN_EPOCH_HOLD_US <= now_us)
        {
            self.held.pop_front();
        }
    }

    fn service(&mut self, now_us: u64, out: &mut Vec<ReceiverAction>) {
        let timers = self.timers();
        if let Some(stream) = &mut self.stream {
            stream.service(now_us, timers, out);
        }
        if self.feedback_due_us.is_some_and(|due_us| now_us >= due_us) {
            self.send_feedback(out);
        }
    }

    fn want_keyframe(&mut self, now_us: u64, out: &mut Vec<ReceiverAction>) {
        let forgot_ltr = self
            .stream
            .as_mut()
            .is_some_and(|stream| stream.acked_ltr.take().is_some());
        if forgot_ltr {
            self.send_feedback(out);
        }
        if let Some(stream) = &mut self.stream {
            stream.want_keyframe(now_us, out);
        }
    }

    fn send_feedback(&mut self, out: &mut Vec<ReceiverAction>) {
        self.feedback_due_us = None;
        let (decodable, ltr) = self.stream.as_ref().map_or((0, 0), |stream| {
            (stream.delivered.unwrap_or(0), stream.acked_ltr.unwrap_or(0))
        });
        for report in self.feedback.drain(decodable, ltr) {
            out.push(ReceiverAction::Send(ViewerDatagram::Feedback(report)));
        }
    }
}

impl StateMachine for Receiver {
    type Event = ReceiverEvent;
    type Action = ReceiverAction;

    fn handle(&mut self, now_us: u64, event: ReceiverEvent, out: &mut Vec<ReceiverAction>) {
        self.expire_held(now_us);
        match event {
            ReceiverEvent::Datagram(datagram) => self.on_datagram(now_us, datagram, out),
            ReceiverEvent::StreamStarted { epoch } => self.start_stream(now_us, epoch, out),
            ReceiverEvent::Rtt { srtt_us } => self.srtt_us = srtt_us,
            ReceiverEvent::KeyframeWanted => self.want_keyframe(now_us, out),
            ReceiverEvent::Tick => {}
        }
        self.service(now_us, out);
    }

    fn next_deadline(&self) -> Option<u64> {
        let held = self
            .held
            .front()
            .map(|held| held.arrived_us + UNKNOWN_EPOCH_HOLD_US);
        let stream = self
            .stream
            .as_ref()
            .and_then(|stream| stream.deadline(self.timers()));
        [held, stream, self.feedback_due_us].into_iter().flatten().min()
    }
}

#[derive(Debug, Clone, Copy)]
struct Timers {
    srtt_us: u64,
}

impl Timers {
    fn give_up_us(self) -> u64 {
        (3 * self.srtt_us).max(MIN_GIVE_UP_US)
    }

    fn keyframe_retry_us(self) -> u64 {
        self.srtt_us + KEYFRAME_REQUEST_GAP_US + self.give_up_us()
    }
}

#[derive(Debug)]
struct Held {
    arrived_us: u64,
    piece: Piece,
}

#[derive(Debug)]
enum Piece {
    Data(VideoFragment),
    Parity(ParityFragment),
}

impl Piece {
    const fn header(&self) -> &FragmentHeader {
        match self {
            Self::Data(fragment) => &fragment.header,
            Self::Parity(fragment) => &fragment.header,
        }
    }

    fn fits_its_frame(&self) -> bool {
        let FragmentHeader { frag, count, .. } = *self.header();
        match self {
            Self::Data(_) => frag < count,
            Self::Parity(_) => count > 0 && usize::from(frag) < fec::parity_count(usize::from(count)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sync {
    AwaitingEntry { since_us: u64, keyframe_only: bool },
    Next(u32),
}

#[derive(Debug)]
struct Stream {
    epoch: u16,
    sync: Sync,
    frames: BTreeMap<u32, Assembly>,
    newest: Option<u32>,
    delivered: Option<u32>,
    acked_ltr: Option<u32>,
}

impl Stream {
    fn new(epoch: u16, now_us: u64) -> Self {
        Self {
            epoch,
            sync: Sync::AwaitingEntry {
                since_us: now_us,
                keyframe_only: false,
            },
            frames: BTreeMap::new(),
            newest: None,
            delivered: None,
            acked_ltr: None,
        }
    }

    fn witness_arrival(&mut self) {
        for assembly in self.frames.values_mut() {
            assembly.witness_arrival();
        }
    }

    fn reveal_tail(&mut self, skipped: u16, now_us: u64) {
        if let Some(assembly) = self.frames.values_mut().next_back() {
            assembly.reveal_tail(skipped, now_us);
        }
    }

    fn insert(&mut self, now_us: u64, piece: Piece, out: &mut Vec<ReceiverAction>) {
        let header = *piece.header();
        if !self.admit(now_us, header, out) {
            return;
        }
        self.reveal_frames_before(header.frame, now_us);
        let assembly = self.frames.entry(header.frame).or_default();
        match piece {
            Piece::Data(fragment) => assembly.add_data(fragment, now_us),
            Piece::Parity(fragment) => assembly.add_parity(fragment, now_us),
        }
    }

    fn admit(&mut self, now_us: u64, header: FragmentHeader, out: &mut Vec<ReceiverAction>) -> bool {
        if self.delivered.is_some_and(|delivered| header.frame <= delivered) {
            return false;
        }
        let entry_point = match self.sync {
            Sync::AwaitingEntry {
                keyframe_only: true, ..
            } => header.flags.contains(FrameFlags::KEYFRAME),
            Sync::AwaitingEntry { .. } | Sync::Next(_) => header.flags.is_entry_point(),
        };
        match self.sync {
            Sync::AwaitingEntry { .. } if !entry_point => false,
            Sync::Next(next) if header.frame < next => false,
            Sync::Next(next) if header.frame - next <= MAX_FRAME_LEAD => true,
            Sync::Next(_) if !entry_point => {
                self.give_up(now_us, out);
                false
            }
            Sync::AwaitingEntry { .. } | Sync::Next(_) => {
                self.frames.clear();
                self.sync = Sync::Next(header.frame);
                self.newest = Some(header.frame);
                true
            }
        }
    }

    fn reveal_frames_before(&mut self, frame: u32, now_us: u64) {
        let Sync::Next(next) = self.sync else {
            return;
        };
        let from = self.newest.map_or(next, |newest| newest.max(next));
        for earlier in from..frame {
            self.frames.entry(earlier).or_default().reveal_all(now_us);
        }
        self.newest = Some(self.newest.map_or(frame, |newest| newest.max(frame)));
    }

    fn service(&mut self, now_us: u64, timers: Timers, out: &mut Vec<ReceiverAction>) {
        self.deliver(out);
        let window = timers.give_up_us();
        if self.holes().any(|hole| now_us >= hole.found_us + window) {
            self.give_up(now_us, out);
            return;
        }
        self.send_nacks(now_us, timers.srtt_us, out);
        if let Sync::AwaitingEntry {
            since_us,
            keyframe_only,
        } = self.sync
            && now_us >= since_us + timers.keyframe_retry_us()
        {
            self.request_keyframe(now_us, keyframe_only, out);
        }
    }

    fn deliver(&mut self, out: &mut Vec<ReceiverAction>) {
        let Sync::Next(mut next) = self.sync else {
            return;
        };
        let entry = self
            .frames
            .range(next..)
            .rev()
            .find(|(_, assembly)| assembly.is_complete() && assembly.flags.is_entry_point())
            .map(|(&frame, _)| frame);
        if let Some(entry) = entry {
            self.frames = self.frames.split_off(&entry);
            next = entry;
        }
        while let Some(slot) = self.frames.first_entry()
            && *slot.key() == next
            && slot.get().is_complete()
        {
            let assembly = slot.remove();
            self.delivered = Some(next);
            if assembly.flags.contains(FrameFlags::LTR) {
                self.acked_ltr = Some(next);
            }
            out.push(ReceiverAction::Frame(assembly.into_frame(self.epoch, next)));
            next = next.wrapping_add(1);
        }
        self.sync = Sync::Next(next);
    }

    fn give_up(&mut self, now_us: u64, out: &mut Vec<ReceiverAction>) {
        self.frames.clear();
        self.newest = None;
        self.request_keyframe(now_us, false, out);
    }

    fn want_keyframe(&mut self, now_us: u64, out: &mut Vec<ReceiverAction>) {
        match self.sync {
            Sync::AwaitingEntry { since_us, .. } => {
                self.sync = Sync::AwaitingEntry {
                    since_us,
                    keyframe_only: true,
                };
            }
            Sync::Next(_) => {
                self.frames.clear();
                self.newest = None;
                self.request_keyframe(now_us, true, out);
            }
        }
    }

    fn request_keyframe(&mut self, now_us: u64, keyframe_only: bool, out: &mut Vec<ReceiverAction>) {
        self.sync = Sync::AwaitingEntry {
            since_us: now_us,
            keyframe_only,
        };
        out.push(ReceiverAction::RequestKeyframe {
            epoch: self.epoch,
            last_good_frame: self.delivered.unwrap_or(0),
        });
    }

    fn send_nacks(&mut self, now_us: u64, srtt_us: u64, out: &mut Vec<ReceiverAction>) {
        for (&frame, assembly) in &mut self.frames {
            let ranges = assembly.take_due_nacks(now_us, srtt_us);
            for chunk in ranges.chunks(MAX_NACK_RANGES) {
                let nack = Nack {
                    epoch: self.epoch,
                    frame,
                    ranges: chunk.to_vec(),
                };
                out.push(ReceiverAction::Send(ViewerDatagram::Nack(nack)));
            }
        }
    }

    fn holes(&self) -> impl Iterator<Item = &Hole> {
        self.frames
            .values()
            .flat_map(|assembly| assembly.holes.values().chain(&assembly.whole))
    }

    fn deadline(&self, timers: Timers) -> Option<u64> {
        let window = timers.give_up_us();
        let holes = self
            .holes()
            .flat_map(|hole| [hole.nack_at(timers.srtt_us), Some(hole.found_us + window)])
            .flatten();
        let retry = match self.sync {
            Sync::AwaitingEntry { since_us, .. } => Some(since_us + timers.keyframe_retry_us()),
            Sync::Next(_) => None,
        };
        holes.chain(retry).min()
    }
}

#[derive(Debug, Clone, Copy)]
struct Hole {
    found_us: u64,
    seen_after: u8,
    nacks: u8,
    nacked_us: u64,
}

impl Hole {
    const fn new(now_us: u64) -> Self {
        Self {
            found_us: now_us,
            seen_after: 1,
            nacks: 0,
            nacked_us: now_us,
        }
    }

    const fn witness_arrival(&mut self) {
        if self.nacks == 0 {
            self.seen_after = self.seen_after.saturating_add(1);
        }
    }

    const fn nack_at(&self, srtt_us: u64) -> Option<u64> {
        match self.nacks {
            0 if self.seen_after >= REORDER_DATAGRAMS => Some(self.found_us),
            0 => Some(self.found_us + REORDER_US),
            1 => Some(self.nacked_us + srtt_us),
            _ => None,
        }
    }

    fn take_nack(&mut self, now_us: u64, srtt_us: u64) -> bool {
        let due = self.nack_at(srtt_us).is_some_and(|at_us| now_us >= at_us);
        if due {
            self.nacks += 1;
            self.nacked_us = now_us;
        }
        due
    }
}

#[derive(Debug, Default)]
struct Assembly {
    flags: FrameFlags,
    timing: Option<FrameTiming>,
    data: Vec<Option<Bytes>>,
    parity: BTreeMap<u16, Bytes>,
    received: usize,
    highest: Option<u16>,
    revealed: u16,
    holes: BTreeMap<u16, Hole>,
    whole: Option<Hole>,
}

impl Assembly {
    fn count(&self) -> u16 {
        u16::try_from(self.data.len()).unwrap_or(u16::MAX)
    }

    fn is_complete(&self) -> bool {
        !self.data.is_empty() && self.received == self.data.len()
    }

    fn witness_arrival(&mut self) {
        for hole in self.holes.values_mut().chain(&mut self.whole) {
            hole.witness_arrival();
        }
    }

    fn learn_count(&mut self, count: u16) -> bool {
        if !self.data.is_empty() {
            return self.count() == count;
        }
        if count == 0 {
            return false;
        }
        self.data = vec![None; usize::from(count)];
        if let Some(whole) = self.whole.take() {
            self.holes = (0..count).map(|frag| (frag, whole)).collect();
            self.revealed = count;
        }
        true
    }

    fn reveal_below(&mut self, end: u16, now_us: u64) {
        let end = end.min(self.count());
        for frag in self.revealed..end {
            if self.data[usize::from(frag)].is_none() {
                self.holes.entry(frag).or_insert(Hole::new(now_us));
            }
        }
        self.revealed = self.revealed.max(end);
    }

    fn reveal_all(&mut self, now_us: u64) {
        if self.data.is_empty() {
            self.whole.get_or_insert(Hole::new(now_us));
        } else {
            self.reveal_below(self.count(), now_us);
        }
    }

    fn reveal_tail(&mut self, skipped: u16, now_us: u64) {
        if let Some(highest) = self.highest {
            let from = self.revealed.max(highest.saturating_add(1));
            self.reveal_below(from.saturating_add(skipped), now_us);
        }
    }

    fn absorb_flags(&mut self, flags: FrameFlags) {
        self.flags = self.flags | flags.without(FrameFlags::RETRANSMIT);
    }

    fn add_data(&mut self, fragment: VideoFragment, now_us: u64) {
        let header = fragment.header;
        if !self.learn_count(header.count) {
            return;
        }
        let Some(slot) = self.data.get_mut(usize::from(header.frag)) else {
            return;
        };
        if slot.is_some() {
            return;
        }
        *slot = Some(fragment.payload);
        self.received += 1;
        self.holes.remove(&header.frag);
        self.absorb_flags(header.flags);
        self.timing = self.timing.or(fragment.timing);
        self.highest = Some(
            self.highest
                .map_or(header.frag, |highest| highest.max(header.frag)),
        );
        self.reveal_below(header.frag, now_us);
        self.recover();
    }

    fn add_parity(&mut self, fragment: ParityFragment, now_us: u64) {
        let header = fragment.header;
        if !self.learn_count(header.count) || usize::from(header.frag) >= fec::parity_count(self.data.len()) {
            return;
        }
        self.absorb_flags(header.flags);
        self.parity.entry(header.frag).or_insert(fragment.payload);
        self.reveal_all(now_us);
        self.recover();
    }

    fn recover(&mut self) {
        let count = self.data.len();
        if self.received == count || self.received + self.parity.len() < count {
            return;
        }
        let Some(shard) = self.shard_len() else {
            return;
        };
        let received = self
            .data
            .iter()
            .enumerate()
            .filter_map(|(index, payload)| Some((index, payload.as_ref()?)));
        let parity = self
            .parity
            .iter()
            .map(|(&index, payload)| (usize::from(index), payload));
        let Some(restored) = fec::recover(count, shard, received, parity) else {
            return;
        };
        for (index, payload) in restored {
            if let Some(slot) = self.data.get_mut(index).filter(|slot| slot.is_none()) {
                *slot = Some(Bytes::from(payload));
                self.received += 1;
                if let Ok(frag) = u16::try_from(index) {
                    self.holes.remove(&frag);
                }
            }
        }
    }

    fn shard_len(&self) -> Option<usize> {
        let shard = self.parity.values().next()?.len();
        let last = self.data.len() - 1;
        let parity_agrees =
            shard > 0 && shard % 2 == 0 && self.parity.values().all(|payload| payload.len() == shard);
        let data_agrees = self.data.iter().enumerate().all(|(index, payload)| {
            payload.as_ref().is_none_or(|payload| {
                if index == last {
                    payload.len() <= shard
                } else {
                    payload.len() == shard
                }
            })
        });
        (parity_agrees && data_agrees).then_some(shard)
    }

    fn take_due_nacks(&mut self, now_us: u64, srtt_us: u64) -> Vec<FragmentRange> {
        if let Some(whole) = &mut self.whole {
            return if whole.take_nack(now_us, srtt_us) {
                vec![WHOLE_FRAME]
            } else {
                Vec::new()
            };
        }
        let mut ranges: Vec<FragmentRange> = Vec::new();
        for (&frag, hole) in &mut self.holes {
            if !hole.take_nack(now_us, srtt_us) {
                continue;
            }
            match ranges.last_mut() {
                Some(range) if u32::from(range.start) + u32::from(range.len) == u32::from(frag) => {
                    range.len += 1;
                }
                _ => ranges.push(FragmentRange { start: frag, len: 1 }),
            }
        }
        ranges
    }

    fn into_frame(self, epoch: u16, frame: u32) -> ReceivedFrame {
        let mut pieces = self.data.into_iter().flatten();
        let data = match (pieces.next(), pieces.next()) {
            (Some(only), None) => only,
            (first, second) => {
                let mut joined = BytesMut::new();
                for piece in first.into_iter().chain(second).chain(pieces) {
                    joined.extend_from_slice(&piece);
                }
                joined.freeze()
            }
        };
        ReceivedFrame {
            epoch,
            frame,
            flags: self.flags,
            timing: self.timing,
            data,
        }
    }
}

#[cfg(test)]
mod tests {
    use openremote_proto::datagram::{AudioPacket, Feedback};

    use super::*;
    use crate::fragment::{self, OutgoingFrame};

    const SRTT: u64 = 10_000;
    const KEY: FrameFlags = FrameFlags::KEYFRAME;
    const DELTA: FrameFlags = FrameFlags::NONE;

    struct Link {
        receiver: Receiver,
        tseq: u32,
        now: u64,
        out: Vec<ReceiverAction>,
    }

    fn payload(frame: u32, frag: u16) -> Bytes {
        Bytes::from([frame.to_be_bytes().as_slice(), &frag.to_be_bytes(), &[0xa5]].concat())
    }

    fn timing(frame: u32) -> FrameTiming {
        FrameTiming {
            capture_us: u64::from(frame) * 1_000,
            host_us: 7,
        }
    }

    impl Link {
        fn new() -> Self {
            Self {
                receiver: Receiver::new(SRTT),
                tseq: 0,
                now: 0,
                out: Vec::new(),
            }
        }

        fn started(epoch: u16) -> Self {
            let mut link = Self::new();
            link.handle(ReceiverEvent::StreamStarted { epoch });
            link
        }

        fn at(&mut self, now: u64) -> &mut Self {
            self.now = now;
            self
        }

        fn handle(&mut self, event: ReceiverEvent) -> &mut Self {
            self.receiver.handle(self.now, event, &mut self.out);
            self
        }

        fn tick(&mut self, now: u64) -> &mut Self {
            self.at(now).handle(ReceiverEvent::Tick)
        }

        fn send(&mut self, payload: HostPayload) -> &mut Self {
            let tseq = self.tseq;
            self.tseq = self.tseq.wrapping_add(1);
            self.handle(ReceiverEvent::Datagram(HostDatagram { tseq, payload }))
        }

        fn piece(&mut self, epoch: u16, frame: u32, frag: u16, count: u16, flags: FrameFlags) -> &mut Self {
            let header = FragmentHeader {
                flags,
                epoch,
                frame,
                frag,
                count,
            };
            let timing = (frag == 0).then(|| timing(frame));
            self.send(HostPayload::Video(VideoFragment {
                header,
                timing,
                payload: payload(frame, frag),
            }))
        }

        fn frag(&mut self, frame: u32, frag: u16, count: u16, flags: FrameFlags) -> &mut Self {
            self.piece(1, frame, frag, count, flags)
        }

        fn whole(&mut self, frame: u32, count: u16, flags: FrameFlags) -> &mut Self {
            for frag in 0..count {
                self.frag(frame, frag, count, flags);
            }
            self
        }

        fn audio(&mut self) -> &mut Self {
            self.send(HostPayload::Audio(AudioPacket {
                flags: 0,
                audio_seq: 0,
                capture_us: 0,
                payload: Bytes::new(),
            }))
        }

        fn lose(&mut self) -> &mut Self {
            self.tseq = self.tseq.wrapping_add(1);
            self
        }

        fn take(&mut self) -> Vec<ReceiverAction> {
            std::mem::take(&mut self.out)
        }

        fn without_feedback(&mut self) -> Vec<ReceiverAction> {
            self.take()
                .into_iter()
                .filter(|action| !matches!(action, ReceiverAction::Send(ViewerDatagram::Feedback(_))))
                .collect()
        }

        fn frames(&mut self) -> Vec<u32> {
            self.take()
                .into_iter()
                .filter_map(|action| match action {
                    ReceiverAction::Frame(frame) => Some(frame.frame),
                    _ => None,
                })
                .collect()
        }

        fn nacks(&mut self) -> Vec<(u32, Vec<(u16, u16)>)> {
            self.take()
                .into_iter()
                .filter_map(|action| match action {
                    ReceiverAction::Send(ViewerDatagram::Nack(nack)) => Some((
                        nack.frame,
                        nack.ranges.iter().map(|range| (range.start, range.len)).collect(),
                    )),
                    _ => None,
                })
                .collect()
        }

        fn keyframe_requests(&mut self) -> Vec<(u16, u32)> {
            self.take()
                .into_iter()
                .filter_map(|action| match action {
                    ReceiverAction::RequestKeyframe {
                        epoch,
                        last_good_frame,
                    } => Some((epoch, last_good_frame)),
                    _ => None,
                })
                .collect()
        }

        fn feedback(&mut self) -> Vec<Feedback> {
            self.take()
                .into_iter()
                .filter_map(|action| match action {
                    ReceiverAction::Send(ViewerDatagram::Feedback(feedback)) => Some(feedback),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn frames_are_delivered_whole_and_in_order() {
        let mut link = Link::started(1);
        link.whole(0, 2, KEY);
        let actions = link.take();
        let [ReceiverAction::Frame(frame)] = actions.as_slice() else {
            panic!("expected one frame, got {actions:?}");
        };
        assert_eq!((frame.epoch, frame.frame, frame.flags), (1, 0, KEY));
        assert_eq!(frame.timing, Some(timing(0)));
        assert_eq!(frame.data, [payload(0, 0), payload(0, 1)].concat());
        link.whole(1, 1, DELTA).whole(2, 3, DELTA);
        assert_eq!(link.frames(), vec![1, 2]);
    }

    #[test]
    fn a_complete_frame_waits_for_an_earlier_incomplete_one() {
        let mut link = Link::started(1);
        link.frag(0, 0, 2, KEY).lose().whole(1, 1, DELTA);
        assert_eq!(link.frames(), Vec::<u32>::new());
        link.frag(0, 1, 2, KEY | FrameFlags::RETRANSMIT);
        assert_eq!(link.frames(), vec![0, 1]);
    }

    #[test]
    fn fragments_before_the_first_entry_point_are_dropped() {
        let mut link = Link::started(1);
        link.whole(4, 1, DELTA);
        assert_eq!(link.frames(), Vec::<u32>::new());
        link.whole(5, 2, KEY).whole(4, 1, DELTA).whole(6, 1, DELTA);
        assert_eq!(link.frames(), vec![5, 6]);
    }

    #[test]
    fn a_hole_is_nacked_once_three_datagrams_have_followed_it() {
        let mut link = Link::started(1);
        link.frag(0, 0, 6, KEY)
            .lose()
            .frag(0, 2, 6, KEY)
            .frag(0, 3, 6, KEY);
        assert_eq!(link.nacks(), vec![]);
        link.frag(0, 4, 6, KEY);
        assert_eq!(link.nacks(), vec![(0, vec![(1, 1)])]);
    }

    #[test]
    fn any_datagram_counts_toward_the_reorder_tolerance() {
        let mut link = Link::started(1);
        link.frag(0, 0, 6, KEY).lose().frag(0, 2, 6, KEY).audio();
        assert_eq!(link.nacks(), vec![]);
        link.audio();
        assert_eq!(link.nacks(), vec![(0, vec![(1, 1)])]);
    }

    #[test]
    fn a_hole_is_nacked_two_milliseconds_after_it_was_found() {
        let mut link = Link::started(1);
        link.frag(0, 0, 6, KEY).lose().frag(0, 2, 6, KEY);
        assert_eq!(link.receiver.next_deadline(), Some(2_000));
        link.tick(1_999);
        assert_eq!(link.nacks(), vec![]);
        link.tick(2_000);
        assert_eq!(link.nacks(), vec![(0, vec![(1, 1)])]);
    }

    #[test]
    fn a_fragment_reordered_inside_the_tolerance_is_not_nacked() {
        let mut link = Link::started(1);
        link.frag(0, 0, 3, KEY).frag(0, 2, 3, KEY);
        link.at(1_000).frag(0, 1, 3, KEY);
        assert_eq!(link.frames(), vec![0]);
        link.tick(10_000);
        assert_eq!(link.nacks(), vec![]);
    }

    #[test]
    fn the_last_fragment_reveals_every_missing_one_before_it() {
        let mut link = Link::started(1);
        link.frag(0, 0, 5, KEY).lose().lose().lose().frag(0, 4, 5, KEY);
        link.tick(2_000);
        assert_eq!(link.nacks(), vec![(0, vec![(1, 3)])]);
    }

    #[test]
    fn a_fragment_of_a_later_frame_reveals_the_tail_of_an_earlier_one() {
        let mut link = Link::started(1);
        link.frag(0, 0, 3, KEY).frag(0, 1, 3, KEY);
        link.tick(50_000);
        assert_eq!(link.nacks(), vec![]);
        link.lose().whole(1, 1, DELTA).tick(52_000);
        assert_eq!(link.nacks(), vec![(0, vec![(2, 1)])]);
    }

    #[test]
    fn a_frame_never_seen_is_nacked_whole_and_then_filled_by_its_fragments() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).lose().lose().whole(2, 1, DELTA);
        assert_eq!(link.frames(), vec![0]);
        link.tick(2_000);
        assert_eq!(link.nacks(), vec![(1, vec![(0, u16::MAX)])]);
        link.whole(1, 2, DELTA);
        assert_eq!(link.frames(), vec![1, 2]);
        link.tick(30_000);
        assert_eq!(link.without_feedback(), vec![]);
    }

    #[test]
    fn a_skipped_transmission_sequence_reveals_the_tail_of_the_newest_frame() {
        let mut link = Link::started(1);
        link.frag(0, 0, 2, KEY).lose().audio().tick(2_000);
        assert_eq!(link.nacks(), vec![(0, vec![(1, 1)])]);
    }

    #[test]
    fn an_unanswered_nack_is_repeated_once_after_srtt() {
        let mut link = Link::started(1);
        link.frag(0, 0, 3, KEY).lose().frag(0, 2, 3, KEY).tick(2_000);
        assert_eq!(link.nacks().len(), 1);
        link.tick(2_000 + SRTT - 1);
        assert_eq!(link.nacks(), vec![]);
        link.tick(2_000 + SRTT);
        assert_eq!(link.nacks(), vec![(0, vec![(1, 1)])]);
        link.tick(39_999);
        assert_eq!(link.nacks(), vec![]);
    }

    #[test]
    fn giving_up_drops_waiting_frames_and_asks_for_a_keyframe() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY)
            .frag(1, 0, 2, DELTA)
            .lose()
            .whole(2, 1, DELTA);
        assert_eq!(link.frames(), vec![0]);
        link.tick(39_999);
        assert_eq!(link.keyframe_requests(), vec![]);
        link.tick(40_000);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
        link.frag(1, 1, 2, DELTA).whole(3, 1, DELTA);
        assert_eq!(link.frames(), Vec::<u32>::new());
        link.whole(4, 1, KEY).whole(5, 1, DELTA);
        assert_eq!(link.frames(), vec![4, 5]);
    }

    #[test]
    fn a_late_copy_of_a_delivered_keyframe_does_not_restart_delivery_after_giving_up() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).frag(3, 0, 2, DELTA);
        assert_eq!(link.frames(), vec![0]);
        link.tick(MIN_GIVE_UP_US);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
        link.whole(0, 1, KEY);
        assert_eq!(link.frames(), Vec::<u32>::new());
        link.whole(4, 1, KEY);
        assert_eq!(link.frames(), vec![4]);
    }

    #[test]
    fn the_give_up_window_is_three_srtt_when_that_exceeds_40_ms() {
        let mut link = Link::started(1);
        link.handle(ReceiverEvent::Rtt { srtt_us: 20_000 });
        link.whole(0, 1, KEY)
            .frag(1, 0, 2, DELTA)
            .lose()
            .whole(2, 1, DELTA);
        link.tick(59_999);
        assert_eq!(link.keyframe_requests(), vec![]);
        link.tick(60_000);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
    }

    #[test]
    fn a_keyframe_request_is_repeated_while_no_entry_point_arrives() {
        let retry = SRTT + 50_000 + 40_000;
        let mut link = Link::started(3);
        assert_eq!(link.receiver.next_deadline(), Some(retry));
        link.tick(retry - 1);
        assert_eq!(link.keyframe_requests(), vec![]);
        link.tick(retry);
        assert_eq!(link.keyframe_requests(), vec![(3, 0)]);
        link.tick(2 * retry);
        assert_eq!(link.keyframe_requests(), vec![(3, 0)]);
        link.at(2 * retry).piece(3, 9, 0, 1, KEY).tick(4 * retry);
        assert_eq!(link.keyframe_requests(), vec![]);
    }

    #[test]
    fn the_keyframe_request_names_the_last_good_frame() {
        let mut link = Link::started(1);
        link.whole(10, 1, KEY)
            .whole(11, 1, DELTA)
            .frag(12, 0, 2, DELTA)
            .lose()
            .whole(13, 1, DELTA);
        link.tick(40_000);
        assert_eq!(link.keyframe_requests(), vec![(1, 11)]);
    }

    #[test]
    fn fragments_of_an_unknown_epoch_wait_for_their_stream_started() {
        let mut link = Link::started(1);
        link.piece(2, 0, 0, 1, KEY).tick(FEEDBACK_INTERVAL_US);
        assert_eq!(link.frames(), Vec::<u32>::new());
        assert_eq!(link.receiver.next_deadline(), Some(UNKNOWN_EPOCH_HOLD_US));
        link.at(99_999).handle(ReceiverEvent::StreamStarted { epoch: 2 });
        let actions = link.take();
        assert!(matches!(actions.as_slice(), [ReceiverAction::Frame(frame)] if frame.epoch == 2));
    }

    #[test]
    fn fragments_of_an_unknown_epoch_are_dropped_after_100_ms() {
        let mut link = Link::started(1);
        link.piece(2, 0, 0, 1, KEY);
        link.at(100_000).handle(ReceiverEvent::StreamStarted { epoch: 2 });
        assert_eq!(link.frames(), Vec::<u32>::new());
    }

    #[test]
    fn datagrams_before_the_first_stream_started_are_held() {
        let mut link = Link::new();
        link.piece(5, 0, 0, 2, KEY).piece(5, 0, 1, 2, KEY);
        link.at(30_000).handle(ReceiverEvent::StreamStarted { epoch: 5 });
        assert_eq!(link.frames(), vec![0]);
    }

    #[test]
    fn stream_started_discards_the_old_epoch() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).frag(1, 0, 2, DELTA);
        link.handle(ReceiverEvent::StreamStarted { epoch: 2 });
        link.frag(1, 1, 2, DELTA).tick(100_000);
        assert_eq!(link.frames(), vec![0]);
        link.piece(2, 0, 0, 1, KEY);
        let actions = link.take();
        assert!(
            actions
                .iter()
                .all(|action| !matches!(action, ReceiverAction::Send(ViewerDatagram::Nack(_))))
        );
        assert!(matches!(actions.as_slice(), [.., ReceiverAction::Frame(frame)] if frame.epoch == 2));
    }

    #[test]
    fn a_repeated_stream_started_for_the_current_epoch_changes_nothing() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).frag(1, 0, 2, DELTA);
        link.handle(ReceiverEvent::StreamStarted { epoch: 1 })
            .frag(1, 1, 2, DELTA);
        assert_eq!(link.frames(), vec![0, 1]);
    }

    fn coded_frame(len: usize, lost: &[u16]) -> (Link, OutgoingFrame) {
        let source = OutgoingFrame {
            epoch: 1,
            frame: 0,
            flags: KEY,
            capture_us: 0,
            data: Bytes::from(
                (0..len)
                    .map(|i| u8::try_from(i % 241 + 1).unwrap())
                    .collect::<Vec<u8>>(),
            ),
        };
        let fragments = fragment::split(&source, 1190).unwrap();
        let parity = fragment::parity(&fragments);
        let mut link = Link::started(1);
        for fragment in fragments {
            if lost.contains(&fragment.header.frag) {
                link.lose();
            } else {
                link.send(HostPayload::Video(fragment));
            }
        }
        for fragment in parity {
            link.send(HostPayload::Parity(fragment));
        }
        (link, source)
    }

    #[test]
    fn a_lost_middle_fragment_is_rebuilt_from_parity() {
        let (mut link, source) = coded_frame(12 * 1162, &[5]);
        let actions = link.take();
        assert!(matches!(
            actions.iter().find(|action| matches!(action, ReceiverAction::Frame(_))),
            Some(ReceiverAction::Frame(frame)) if frame.data == source.data
        ));
    }

    #[test]
    fn a_lost_fragment_rebuilt_before_its_nack_is_due_is_never_nacked() {
        let (mut link, source) = coded_frame(12 * 1162, &[11]);
        link.tick(30_000);
        let actions = link.take();
        let frames: Vec<&ReceivedFrame> = actions
            .iter()
            .filter_map(|action| match action {
                ReceiverAction::Frame(frame) => Some(frame),
                _ => None,
            })
            .collect();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].data, source.data);
        assert!(
            actions
                .iter()
                .all(|action| !matches!(action, ReceiverAction::Send(ViewerDatagram::Nack(_))))
        );
    }

    #[test]
    fn a_rebuilt_last_fragment_keeps_its_zero_padding() {
        let (mut link, source) = coded_frame(2 * 1162 + 100, &[2]);
        let actions = link.take();
        let Some(ReceiverAction::Frame(frame)) = actions
            .iter()
            .find(|action| matches!(action, ReceiverAction::Frame(_)))
        else {
            panic!("no frame in {actions:?}");
        };
        assert_eq!(frame.data.len(), 3 * 1162);
        assert_eq!(frame.data[..source.data.len()], source.data[..]);
        assert!(frame.data[source.data.len()..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn a_rebuilt_first_fragment_has_no_timing() {
        let (mut link, source) = coded_frame(3 * 1162, &[0]);
        let actions = link.take();
        assert!(matches!(
            actions.as_slice(),
            [ReceiverAction::Frame(frame)] if frame.timing.is_none() && frame.data == source.data
        ));
    }

    #[test]
    fn too_many_losses_for_parity_fall_back_to_nacks() {
        let (mut link, _) = coded_frame(5 * 1162, &[1, 2]);
        link.tick(2_000);
        assert_eq!(link.nacks(), vec![(0, vec![(1, 2)])]);
    }

    #[test]
    fn a_wanted_keyframe_drops_waiting_frames_and_asks_the_host_for_one() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).whole(1, 1, DELTA).frag(2, 0, 2, DELTA);
        assert_eq!(link.frames(), vec![0, 1]);
        link.handle(ReceiverEvent::KeyframeWanted);
        assert_eq!(link.keyframe_requests(), vec![(1, 1)]);
        link.frag(2, 1, 2, DELTA).whole(3, 1, DELTA);
        assert_eq!(link.frames(), Vec::<u32>::new());
        link.whole(4, 1, KEY).whole(5, 1, DELTA);
        assert_eq!(link.frames(), vec![4, 5]);
    }

    #[test]
    fn a_recovery_frame_cannot_end_the_wait_for_a_wanted_keyframe() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY);
        link.take();
        link.handle(ReceiverEvent::KeyframeWanted);
        link.take();
        link.whole(1, 1, FrameFlags::RECOVERY);
        assert_eq!(link.frames(), Vec::<u32>::new());
        link.whole(2, 1, KEY);
        assert_eq!(link.frames(), vec![2]);
    }

    #[test]
    fn a_wanted_keyframe_is_asked_for_at_the_give_up_pace() {
        let retry = SRTT + 50_000 + 40_000;
        let mut link = Link::started(1);
        link.whole(0, 1, KEY);
        link.take();
        link.handle(ReceiverEvent::KeyframeWanted);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
        link.handle(ReceiverEvent::KeyframeWanted);
        link.tick(retry - 1);
        assert_eq!(link.keyframe_requests(), vec![]);
        link.tick(retry);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
        link.at(retry).whole(1, 1, FrameFlags::RECOVERY).tick(2 * retry);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
    }

    #[test]
    fn a_keyframe_wanted_while_one_is_already_awaited_sends_nothing_new() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).frag(3, 0, 2, DELTA).tick(MIN_GIVE_UP_US);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
        link.handle(ReceiverEvent::KeyframeWanted);
        assert_eq!(link.keyframe_requests(), vec![]);
        link.whole(2, 1, FrameFlags::RECOVERY);
        assert_eq!(link.frames(), Vec::<u32>::new());
    }

    #[test]
    fn a_wanted_keyframe_withdraws_the_acknowledged_ltr_frame_at_once_and_before_asking() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).whole(1, 1, FrameFlags::LTR);
        link.take();
        link.handle(ReceiverEvent::KeyframeWanted);
        let actions = link.take();
        let [
            ReceiverAction::Send(ViewerDatagram::Feedback(report)),
            ReceiverAction::RequestKeyframe { .. },
        ] = actions.as_slice()
        else {
            panic!("expected feedback and then a request, got {actions:?}");
        };
        assert_eq!(report.acked_ltr_frame, 0);
        link.whole(2, 1, DELTA).tick(FEEDBACK_INTERVAL_US);
        assert_eq!(link.feedback()[0].acked_ltr_frame, 0);
    }

    #[test]
    fn a_wanted_keyframe_without_an_acknowledged_ltr_frame_waits_for_the_usual_feedback() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY);
        link.take();
        link.handle(ReceiverEvent::KeyframeWanted);
        assert_eq!(link.feedback(), vec![]);
    }

    #[test]
    fn a_keyframe_wanted_before_any_stream_does_nothing() {
        let mut link = Link::new();
        link.handle(ReceiverEvent::KeyframeWanted);
        assert_eq!(link.take(), vec![]);
        assert_eq!(link.receiver.next_deadline(), None);
    }

    #[test]
    fn feedback_reports_every_20_ms_with_the_decodable_and_ltr_frames() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY)
            .whole(1, 1, FrameFlags::LTR)
            .whole(2, 1, DELTA);
        link.take();
        assert_eq!(link.receiver.next_deadline(), Some(FEEDBACK_INTERVAL_US));
        link.tick(FEEDBACK_INTERVAL_US);
        let reports = link.feedback();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].arrivals, vec![Some(0), Some(0), Some(0)]);
        assert_eq!(
            (reports[0].highest_decodable_frame, reports[0].acked_ltr_frame),
            (2, 1)
        );
        link.tick(2 * FEEDBACK_INTERVAL_US);
        assert_eq!(link.feedback(), vec![]);
        assert_eq!(link.receiver.next_deadline(), None);
    }

    #[test]
    fn a_complete_keyframe_supersedes_frames_waiting_on_holes() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY)
            .frag(1, 0, 2, DELTA)
            .lose()
            .whole(2, 1, DELTA)
            .whole(3, 2, KEY);
        assert_eq!(link.frames(), vec![0, 3]);
        link.tick(100_000);
        assert_eq!(
            link.take()
                .iter()
                .filter(|action| !matches!(action, ReceiverAction::Send(ViewerDatagram::Feedback(_))))
                .count(),
            0
        );
    }

    #[test]
    fn a_recovery_frame_restarts_delivery_after_giving_up() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY | FrameFlags::LTR)
            .frag(1, 0, 2, DELTA)
            .lose()
            .whole(2, 1, DELTA)
            .tick(40_000);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
        link.whole(3, 1, DELTA)
            .whole(4, 1, FrameFlags::RECOVERY)
            .whole(5, 1, DELTA);
        assert_eq!(link.frames(), vec![4, 5]);
    }

    #[test]
    fn a_frame_far_beyond_the_expected_one_forces_a_keyframe_request() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).whole(1 + MAX_FRAME_LEAD, 1, DELTA);
        assert_eq!(link.frames(), vec![0]);
        link.whole(2 + MAX_FRAME_LEAD, 1, DELTA);
        assert_eq!(link.keyframe_requests(), vec![(1, 0)]);
        link.whole(1_000, 1, KEY);
        assert_eq!(link.frames(), vec![1_000]);
    }

    #[test]
    fn a_keyframe_far_ahead_resynchronises_at_once() {
        let mut link = Link::started(1);
        link.whole(0, 1, KEY).frag(1, 0, 2, DELTA).whole(5_000, 1, KEY);
        assert_eq!(link.frames(), vec![0, 5_000]);
        link.tick(100_000);
        assert_eq!(link.keyframe_requests(), vec![]);
    }

    #[test]
    fn duplicate_and_inconsistent_fragments_are_ignored() {
        let mut link = Link::started(1);
        link.frag(0, 0, 3, KEY)
            .frag(0, 0, 3, KEY)
            .frag(0, 1, 2, KEY)
            .frag(0, 7, 3, KEY)
            .frag(0, 1, 3, KEY);
        assert_eq!(link.frames(), Vec::<u32>::new());
        link.frag(0, 2, 3, KEY);
        assert_eq!(link.frames(), vec![0]);
    }

    type SendPiece = fn(&mut Link, u32, u16, u16, FrameFlags);

    fn data_piece(link: &mut Link, frame: u32, frag: u16, count: u16, flags: FrameFlags) {
        link.frag(frame, frag, count, flags);
    }

    fn parity_piece(link: &mut Link, frame: u32, frag: u16, count: u16, flags: FrameFlags) {
        let header = FragmentHeader {
            flags,
            epoch: 1,
            frame,
            frag,
            count,
        };
        link.send(HostPayload::Parity(ParityFragment {
            header,
            payload: payload(frame, frag),
        }));
    }

    #[test]
    fn a_keyframe_piece_that_cannot_belong_to_its_frame_does_not_open_the_stream() {
        let malformed: [(SendPiece, u16, u16); 4] = [
            (data_piece, 0, 0),
            (data_piece, 3, 2),
            (parity_piece, 1, 2),
            (parity_piece, 0, 0),
        ];
        for (case, (send, frag, count)) in malformed.into_iter().enumerate() {
            let mut link = Link::started(1);
            send(&mut link, 0, frag, count, KEY);
            link.whole(0, count.max(1), DELTA);
            assert_eq!(link.frames(), Vec::<u32>::new(), "case {case}");
            link.whole(1, 1, KEY);
            assert_eq!(link.frames(), vec![1], "case {case}");
        }
    }

    #[test]
    fn pieces_that_cannot_belong_to_their_frame_are_not_held_for_a_later_epoch() {
        let mut link = Link::new();
        link.piece(1, 0, 2, 2, KEY);
        link.handle(ReceiverEvent::StreamStarted { epoch: 1 });
        link.frag(0, 0, 2, DELTA).frag(0, 1, 2, DELTA);
        assert_eq!(link.frames(), Vec::<u32>::new());
    }

    #[test]
    fn older_epochs_are_dropped_not_held() {
        let mut link = Link::started(5);
        link.piece(4, 0, 0, 1, KEY).tick(FEEDBACK_INTERVAL_US);
        assert_eq!(link.receiver.next_deadline(), Some(SRTT + 50_000 + 40_000));
        link.handle(ReceiverEvent::StreamStarted { epoch: 4 });
        assert_eq!(link.frames(), Vec::<u32>::new());
    }
}
