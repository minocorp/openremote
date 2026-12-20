use std::ops::RangeInclusive;

use bytes::{Buf, BufMut, Bytes, BytesMut};

const VIDEO: u8 = 0x10;
const PARITY: u8 = 0x11;
const AUDIO: u8 = 0x12;
const CURSOR: u8 = 0x13;
const TIME_REPLY: u8 = 0x14;
const POINTER: u8 = 0x20;
const FEEDBACK: u8 = 0x21;
const NACK: u8 = 0x22;
const TIME_REQUEST: u8 = 0x23;

const HOST_TYPES: RangeInclusive<u8> = 0x10..=0x1f;
const VIEWER_TYPES: RangeInclusive<u8> = 0x20..=0x2f;

pub const FRAGMENT_HEADER_LEN: usize = 16;
pub const FIRST_FRAGMENT_HEADER_LEN: usize = FRAGMENT_HEADER_LEN + TIMING_LEN;
pub const ARRIVAL_UNIT_US: u64 = 64;
pub const MAX_ARRIVAL_DELTA: u16 = 0xfffe;

const TIMING_LEN: usize = 12;
const ARRIVAL_LOST: u16 = 0xffff;
const AUDIO_HEADER_LEN: usize = 20;
const CURSOR_LEN: usize = 16;
const TIME_REPLY_LEN: usize = 32;
const POINTER_LEN: usize = 12;
const FEEDBACK_HEADER_LEN: usize = 16;
const FEEDBACK_TRAILER_LEN: usize = 8;
const NACK_HEADER_LEN: usize = 12;
const NACK_RANGE_LEN: usize = 4;
const TIME_REQUEST_LEN: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DatagramError {
    #[error("empty datagram")]
    Empty,
    #[error("unknown datagram type {0:#04x}")]
    UnknownType(u8),
    #[error("datagram type {0:#04x} travels in the other direction")]
    WrongDirection(u8),
    #[error("datagram type {kind:#04x} needs {needed} bytes but has {got}")]
    Truncated { kind: u8, needed: usize, got: usize },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FrameFlags(u8);

impl FrameFlags {
    pub const NONE: Self = Self(0);
    pub const KEYFRAME: Self = Self(0x01);
    pub const RETRANSMIT: Self = Self(0x02);
    pub const LTR: Self = Self(0x04);
    pub const RECOVERY: Self = Self(0x08);

    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0
    }

    #[must_use]
    pub const fn with(self, flag: Self) -> Self {
        Self(self.0 | flag.0)
    }

    #[must_use]
    pub const fn without(self, flag: Self) -> Self {
        Self(self.0 & !flag.0)
    }

    pub const fn is_entry_point(self) -> bool {
        self.0 & (Self::KEYFRAME.0 | Self::RECOVERY.0) != 0
    }
}

impl std::ops::BitOr for FrameFlags {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        self.with(other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FragmentHeader {
    pub flags: FrameFlags,
    pub epoch: u16,
    pub frame: u32,
    pub frag: u16,
    pub count: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FrameTiming {
    pub capture_us: u64,
    pub host_us: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFragment {
    pub header: FragmentHeader,
    pub timing: Option<FrameTiming>,
    pub payload: Bytes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParityFragment {
    pub header: FragmentHeader,
    pub payload: Bytes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPacket {
    pub flags: u8,
    pub audio_seq: u32,
    pub capture_us: u64,
    pub payload: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CursorPosition {
    pub display: u16,
    pub x: u16,
    pub y: u16,
    pub applied_input_seq: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeReply {
    pub t1: u64,
    pub t2: u64,
    pub t3: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPayload {
    Video(VideoFragment),
    Parity(ParityFragment),
    Audio(AudioPacket),
    Cursor(CursorPosition),
    TimeReply(TimeReply),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostDatagram {
    pub tseq: u32,
    pub payload: HostPayload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PointerMove {
    pub display: u16,
    pub seq: u32,
    pub x: u16,
    pub y: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feedback {
    pub base_tseq: u32,
    pub base_arrival_us: u64,
    pub arrivals: Vec<Option<u16>>,
    pub highest_decodable_frame: u32,
    pub acked_ltr_frame: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FragmentRange {
    pub start: u16,
    pub len: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nack {
    pub epoch: u16,
    pub frame: u32,
    pub ranges: Vec<FragmentRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeRequest {
    pub t1: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewerDatagram {
    Pointer(PointerMove),
    Feedback(Feedback),
    Nack(Nack),
    TimeRequest(TimeRequest),
}

impl HostDatagram {
    pub fn encode(&self) -> Bytes {
        let mut buf = BytesMut::with_capacity(self.encoded_len());
        self.encode_into(&mut buf);
        buf.freeze()
    }

    pub fn encoded_len(&self) -> usize {
        self.payload.encoded_len()
    }

    pub fn encode_into(&self, buf: &mut BytesMut) {
        match &self.payload {
            HostPayload::Video(video) => {
                put_fragment_header(buf, VIDEO, self.tseq, &video.header);
                if video.header.frag == 0 {
                    let timing = video.timing.unwrap_or_default();
                    buf.put_u64(timing.capture_us);
                    buf.put_u32(timing.host_us);
                }
                buf.put_slice(&video.payload);
            }
            HostPayload::Parity(parity) => {
                put_fragment_header(buf, PARITY, self.tseq, &parity.header);
                buf.put_slice(&parity.payload);
            }
            HostPayload::Audio(audio) => {
                put_head(buf, AUDIO, audio.flags, 0);
                buf.put_u32(self.tseq);
                buf.put_u32(audio.audio_seq);
                buf.put_u64(audio.capture_us);
                buf.put_slice(&audio.payload);
            }
            HostPayload::Cursor(cursor) => {
                put_head(buf, CURSOR, 0, cursor.display);
                buf.put_u32(self.tseq);
                buf.put_u16(cursor.x);
                buf.put_u16(cursor.y);
                buf.put_u32(cursor.applied_input_seq);
            }
            HostPayload::TimeReply(reply) => {
                put_head(buf, TIME_REPLY, 0, 0);
                buf.put_u32(self.tseq);
                buf.put_u64(reply.t1);
                buf.put_u64(reply.t2);
                buf.put_u64(reply.t3);
            }
        }
    }

    pub fn parse(bytes: Bytes) -> Result<Self, DatagramError> {
        let kind = kind_of(&bytes, &HOST_TYPES, &VIEWER_TYPES)?;
        let mut reader = Reader { kind, bytes };
        match kind {
            VIDEO => reader.video(),
            PARITY => reader.parity(),
            AUDIO => reader.audio(),
            CURSOR => reader.cursor(),
            TIME_REPLY => reader.time_reply(),
            _ => Err(DatagramError::UnknownType(kind)),
        }
    }
}

impl HostPayload {
    pub fn encoded_len(&self) -> usize {
        match self {
            Self::Video(video) => video_header_len(video.header.frag) + video.payload.len(),
            Self::Parity(parity) => FRAGMENT_HEADER_LEN + parity.payload.len(),
            Self::Audio(audio) => AUDIO_HEADER_LEN + audio.payload.len(),
            Self::Cursor(_) => CURSOR_LEN,
            Self::TimeReply(_) => TIME_REPLY_LEN,
        }
    }
}

impl ViewerDatagram {
    pub fn encode(&self) -> Bytes {
        let mut buf = BytesMut::with_capacity(self.encoded_len());
        self.encode_into(&mut buf);
        buf.freeze()
    }

    pub fn encoded_len(&self) -> usize {
        match self {
            Self::Pointer(_) => POINTER_LEN,
            Self::Feedback(feedback) => feedback_len(feedback.arrivals.len()),
            Self::Nack(nack) => nack_len(nack.ranges.len()),
            Self::TimeRequest(_) => TIME_REQUEST_LEN,
        }
    }

    pub fn encode_into(&self, buf: &mut BytesMut) {
        match self {
            Self::Pointer(pointer) => {
                put_head(buf, POINTER, 0, pointer.display);
                buf.put_u32(pointer.seq);
                buf.put_u16(pointer.x);
                buf.put_u16(pointer.y);
            }
            Self::Feedback(feedback) => {
                put_head(buf, FEEDBACK, 0, len_u16(feedback.arrivals.len()));
                buf.put_u32(feedback.base_tseq);
                buf.put_u64(feedback.base_arrival_us);
                for arrival in &feedback.arrivals {
                    buf.put_u16(arrival.map_or(ARRIVAL_LOST, |delta| delta.min(MAX_ARRIVAL_DELTA)));
                }
                buf.put_u32(feedback.highest_decodable_frame);
                buf.put_u32(feedback.acked_ltr_frame);
            }
            Self::Nack(nack) => {
                put_head(buf, NACK, 0, nack.epoch);
                buf.put_u32(nack.frame);
                buf.put_u16(len_u16(nack.ranges.len()));
                buf.put_u16(0);
                for range in &nack.ranges {
                    buf.put_u16(range.start);
                    buf.put_u16(range.len);
                }
            }
            Self::TimeRequest(request) => {
                put_head(buf, TIME_REQUEST, 0, 0);
                buf.put_u64(request.t1);
            }
        }
    }

    pub fn parse(bytes: Bytes) -> Result<Self, DatagramError> {
        let kind = kind_of(&bytes, &VIEWER_TYPES, &HOST_TYPES)?;
        let mut reader = Reader { kind, bytes };
        match kind {
            POINTER => reader.pointer(),
            FEEDBACK => reader.feedback(),
            NACK => reader.nack(),
            TIME_REQUEST => reader.time_request(),
            _ => Err(DatagramError::UnknownType(kind)),
        }
    }
}

pub const fn feedback_len(arrivals: usize) -> usize {
    FEEDBACK_HEADER_LEN + 2 * arrivals + FEEDBACK_TRAILER_LEN
}

pub const fn nack_len(ranges: usize) -> usize {
    NACK_HEADER_LEN + NACK_RANGE_LEN * ranges
}

const fn video_header_len(frag: u16) -> usize {
    if frag == 0 {
        FIRST_FRAGMENT_HEADER_LEN
    } else {
        FRAGMENT_HEADER_LEN
    }
}

fn len_u16(len: usize) -> u16 {
    u16::try_from(len).unwrap_or(u16::MAX)
}

fn put_head(buf: &mut BytesMut, kind: u8, a: u8, b: u16) {
    buf.put_u8(kind);
    buf.put_u8(a);
    buf.put_u16(b);
}

fn put_fragment_header(buf: &mut BytesMut, kind: u8, tseq: u32, header: &FragmentHeader) {
    put_head(buf, kind, header.flags.bits(), header.epoch);
    buf.put_u32(tseq);
    buf.put_u32(header.frame);
    buf.put_u16(header.frag);
    buf.put_u16(header.count);
}

fn kind_of(
    bytes: &Bytes,
    ours: &RangeInclusive<u8>,
    theirs: &RangeInclusive<u8>,
) -> Result<u8, DatagramError> {
    let kind = *bytes.first().ok_or(DatagramError::Empty)?;
    if theirs.contains(&kind) {
        return Err(DatagramError::WrongDirection(kind));
    }
    if !ours.contains(&kind) {
        return Err(DatagramError::UnknownType(kind));
    }
    Ok(kind)
}

struct Reader {
    kind: u8,
    bytes: Bytes,
}

impl Reader {
    fn need(&self, needed: usize) -> Result<(), DatagramError> {
        if self.bytes.len() < needed {
            return Err(DatagramError::Truncated {
                kind: self.kind,
                needed,
                got: self.bytes.len(),
            });
        }
        Ok(())
    }

    fn head(&mut self, fixed: usize) -> Result<(u8, u16), DatagramError> {
        self.need(fixed)?;
        self.bytes.advance(1);
        Ok((self.bytes.get_u8(), self.bytes.get_u16()))
    }

    fn fragment_header(&mut self) -> Result<(u32, FragmentHeader), DatagramError> {
        let (flags, epoch) = self.head(FRAGMENT_HEADER_LEN)?;
        let tseq = self.bytes.get_u32();
        let header = FragmentHeader {
            flags: FrameFlags::from_bits(flags),
            epoch,
            frame: self.bytes.get_u32(),
            frag: self.bytes.get_u16(),
            count: self.bytes.get_u16(),
        };
        Ok((tseq, header))
    }

    fn video(&mut self) -> Result<HostDatagram, DatagramError> {
        let (tseq, header) = self.fragment_header()?;
        let timing = if header.frag == 0 {
            self.need_more(TIMING_LEN, FIRST_FRAGMENT_HEADER_LEN)?;
            Some(FrameTiming {
                capture_us: self.bytes.get_u64(),
                host_us: self.bytes.get_u32(),
            })
        } else {
            None
        };
        let payload = std::mem::take(&mut self.bytes);
        Ok(HostDatagram {
            tseq,
            payload: HostPayload::Video(VideoFragment {
                header,
                timing,
                payload,
            }),
        })
    }

    fn parity(&mut self) -> Result<HostDatagram, DatagramError> {
        let (tseq, header) = self.fragment_header()?;
        let payload = std::mem::take(&mut self.bytes);
        Ok(HostDatagram {
            tseq,
            payload: HostPayload::Parity(ParityFragment { header, payload }),
        })
    }

    fn audio(&mut self) -> Result<HostDatagram, DatagramError> {
        let (flags, _) = self.head(AUDIO_HEADER_LEN)?;
        let tseq = self.bytes.get_u32();
        let audio_seq = self.bytes.get_u32();
        let capture_us = self.bytes.get_u64();
        let payload = std::mem::take(&mut self.bytes);
        Ok(HostDatagram {
            tseq,
            payload: HostPayload::Audio(AudioPacket {
                flags,
                audio_seq,
                capture_us,
                payload,
            }),
        })
    }

    fn cursor(&mut self) -> Result<HostDatagram, DatagramError> {
        let (_, display) = self.head(CURSOR_LEN)?;
        let tseq = self.bytes.get_u32();
        let cursor = CursorPosition {
            display,
            x: self.bytes.get_u16(),
            y: self.bytes.get_u16(),
            applied_input_seq: self.bytes.get_u32(),
        };
        Ok(HostDatagram {
            tseq,
            payload: HostPayload::Cursor(cursor),
        })
    }

    fn time_reply(&mut self) -> Result<HostDatagram, DatagramError> {
        self.head(TIME_REPLY_LEN)?;
        let tseq = self.bytes.get_u32();
        let reply = TimeReply {
            t1: self.bytes.get_u64(),
            t2: self.bytes.get_u64(),
            t3: self.bytes.get_u64(),
        };
        Ok(HostDatagram {
            tseq,
            payload: HostPayload::TimeReply(reply),
        })
    }

    fn pointer(&mut self) -> Result<ViewerDatagram, DatagramError> {
        let (_, display) = self.head(POINTER_LEN)?;
        Ok(ViewerDatagram::Pointer(PointerMove {
            display,
            seq: self.bytes.get_u32(),
            x: self.bytes.get_u16(),
            y: self.bytes.get_u16(),
        }))
    }

    fn feedback(&mut self) -> Result<ViewerDatagram, DatagramError> {
        let (_, count) = self.head(FEEDBACK_HEADER_LEN)?;
        let count = usize::from(count);
        let base_tseq = self.bytes.get_u32();
        let base_arrival_us = self.bytes.get_u64();
        self.need_more(2 * count + FEEDBACK_TRAILER_LEN, feedback_len(count))?;
        let arrivals = (0..count)
            .map(|_| Some(self.bytes.get_u16()).filter(|&delta| delta != ARRIVAL_LOST))
            .collect();
        Ok(ViewerDatagram::Feedback(Feedback {
            base_tseq,
            base_arrival_us,
            arrivals,
            highest_decodable_frame: self.bytes.get_u32(),
            acked_ltr_frame: self.bytes.get_u32(),
        }))
    }

    fn nack(&mut self) -> Result<ViewerDatagram, DatagramError> {
        let (_, epoch) = self.head(NACK_HEADER_LEN)?;
        let frame = self.bytes.get_u32();
        let count = usize::from(self.bytes.get_u16());
        self.bytes.advance(2);
        self.need_more(NACK_RANGE_LEN * count, nack_len(count))?;
        let ranges = (0..count)
            .map(|_| FragmentRange {
                start: self.bytes.get_u16(),
                len: self.bytes.get_u16(),
            })
            .collect();
        Ok(ViewerDatagram::Nack(Nack { epoch, frame, ranges }))
    }

    fn time_request(&mut self) -> Result<ViewerDatagram, DatagramError> {
        self.head(TIME_REQUEST_LEN)?;
        Ok(ViewerDatagram::TimeRequest(TimeRequest {
            t1: self.bytes.get_u64(),
        }))
    }

    fn need_more(&self, remaining: usize, total: usize) -> Result<(), DatagramError> {
        if self.bytes.len() < remaining {
            let got = total - remaining + self.bytes.len();
            return Err(DatagramError::Truncated {
                kind: self.kind,
                needed: total,
                got,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(frag: u16) -> FragmentHeader {
        FragmentHeader {
            flags: FrameFlags::KEYFRAME | FrameFlags::LTR,
            epoch: 0xbeef,
            frame: 0x0102_0304,
            frag,
            count: 9,
        }
    }

    fn host_samples() -> Vec<HostDatagram> {
        let payloads = [
            HostPayload::Video(VideoFragment {
                header: header(0),
                timing: Some(FrameTiming {
                    capture_us: 0x1122_3344_5566_7788,
                    host_us: 0x99aa_bbcc,
                }),
                payload: Bytes::from_static(b"first"),
            }),
            HostPayload::Video(VideoFragment {
                header: header(3),
                timing: None,
                payload: Bytes::from_static(b"later"),
            }),
            HostPayload::Parity(ParityFragment {
                header: header(1),
                payload: Bytes::from_static(b"parity"),
            }),
            HostPayload::Audio(AudioPacket {
                flags: 0x01,
                audio_seq: 77,
                capture_us: 123_456,
                payload: Bytes::from_static(b"opus"),
            }),
            HostPayload::Cursor(CursorPosition {
                display: 2,
                x: 0x1234,
                y: 0xfedc,
                applied_input_seq: 42,
            }),
            HostPayload::TimeReply(TimeReply { t1: 1, t2: 2, t3: 3 }),
        ];
        payloads
            .into_iter()
            .zip(0xffff_fff0_u32..)
            .map(|(payload, tseq)| HostDatagram { tseq, payload })
            .collect()
    }

    fn viewer_samples() -> Vec<ViewerDatagram> {
        vec![
            ViewerDatagram::Pointer(PointerMove {
                display: 3,
                seq: 9,
                x: 100,
                y: 65535,
            }),
            ViewerDatagram::Feedback(Feedback {
                base_tseq: 500,
                base_arrival_us: 9_000_000,
                arrivals: vec![Some(0), None, Some(MAX_ARRIVAL_DELTA), Some(17)],
                highest_decodable_frame: 41,
                acked_ltr_frame: 40,
            }),
            ViewerDatagram::Nack(Nack {
                epoch: 7,
                frame: 1000,
                ranges: vec![
                    FragmentRange { start: 2, len: 3 },
                    FragmentRange { start: 9, len: 1 },
                ],
            }),
            ViewerDatagram::TimeRequest(TimeRequest { t1: 0xdead_beef }),
        ]
    }

    #[test]
    fn every_host_datagram_survives_a_round_trip() {
        for datagram in host_samples() {
            assert_eq!(HostDatagram::parse(datagram.encode()), Ok(datagram));
        }
    }

    #[test]
    fn every_viewer_datagram_survives_a_round_trip() {
        for datagram in viewer_samples() {
            assert_eq!(ViewerDatagram::parse(datagram.encode()), Ok(datagram));
        }
    }

    #[test]
    fn encoded_len_matches_the_bytes_written() {
        for datagram in host_samples() {
            assert_eq!(datagram.encode().len(), datagram.encoded_len());
        }
        for datagram in viewer_samples() {
            assert_eq!(datagram.encode().len(), datagram.encoded_len());
        }
    }

    #[test]
    fn host_layouts_are_big_endian_as_specified() {
        let expected: [&[u8]; 6] = [
            &[
                0x10, 0x05, 0xbe, 0xef, 0xff, 0xff, 0xff, 0xf0, 0x01, 0x02, 0x03, 0x04, 0x00, 0x00, 0x00,
                0x09, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, b'f', b'i',
                b'r', b's', b't',
            ],
            &[
                0x10, 0x05, 0xbe, 0xef, 0xff, 0xff, 0xff, 0xf1, 0x01, 0x02, 0x03, 0x04, 0x00, 0x03, 0x00,
                0x09, b'l', b'a', b't', b'e', b'r',
            ],
            &[
                0x11, 0x05, 0xbe, 0xef, 0xff, 0xff, 0xff, 0xf2, 0x01, 0x02, 0x03, 0x04, 0x00, 0x01, 0x00,
                0x09, b'p', b'a', b'r', b'i', b't', b'y',
            ],
            &[
                0x12, 0x01, 0x00, 0x00, 0xff, 0xff, 0xff, 0xf3, 0x00, 0x00, 0x00, 77, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x01, 0xe2, 0x40, b'o', b'p', b'u', b's',
            ],
            &[
                0x13, 0x00, 0x00, 0x02, 0xff, 0xff, 0xff, 0xf4, 0x12, 0x34, 0xfe, 0xdc, 0x00, 0x00, 0x00, 42,
            ],
            &[
                0x14, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xf5, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0,
                2, 0, 0, 0, 0, 0, 0, 0, 3,
            ],
        ];
        for (datagram, bytes) in host_samples().iter().zip(expected) {
            assert_eq!(&datagram.encode()[..], bytes, "{datagram:?}");
        }
    }

    #[test]
    fn viewer_layouts_are_big_endian_as_specified() {
        let expected: [&[u8]; 4] = [
            &[
                0x20, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x09, 0x00, 0x64, 0xff, 0xff,
            ],
            &[
                0x21, 0x00, 0x00, 0x04, 0x00, 0x00, 0x01, 0xf4, 0x00, 0x00, 0x00, 0x00, 0x00, 0x89, 0x54,
                0x40, 0x00, 0x00, 0xff, 0xff, 0xff, 0xfe, 0x00, 0x11, 0x00, 0x00, 0x00, 41, 0x00, 0x00, 0x00,
                40,
            ],
            &[
                0x22, 0x00, 0x00, 0x07, 0x00, 0x00, 0x03, 0xe8, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00,
                0x03, 0x00, 0x09, 0x00, 0x01,
            ],
            &[
                0x23, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xde, 0xad, 0xbe, 0xef,
            ],
        ];
        for (datagram, bytes) in viewer_samples().iter().zip(expected) {
            assert_eq!(&datagram.encode()[..], bytes, "{datagram:?}");
        }
    }

    #[test]
    fn timing_is_written_only_for_the_first_fragment() {
        let mut first = VideoFragment {
            header: header(0),
            timing: None,
            payload: Bytes::new(),
        };
        let encoded = HostDatagram {
            tseq: 0,
            payload: HostPayload::Video(first.clone()),
        }
        .encode();
        assert_eq!(encoded.len(), FIRST_FRAGMENT_HEADER_LEN);
        first.header.frag = 1;
        first.timing = Some(FrameTiming {
            capture_us: 5,
            host_us: 6,
        });
        let encoded = HostDatagram {
            tseq: 0,
            payload: HostPayload::Video(first),
        }
        .encode();
        assert_eq!(encoded.len(), FRAGMENT_HEADER_LEN);
    }

    #[test]
    fn payloads_are_slices_of_the_received_buffer() {
        for datagram in host_samples() {
            let encoded = datagram.encode();
            let range = encoded.as_ptr_range();
            let payload = match HostDatagram::parse(encoded.clone()).unwrap().payload {
                HostPayload::Video(video) => video.payload,
                HostPayload::Parity(parity) => parity.payload,
                HostPayload::Audio(audio) => audio.payload,
                HostPayload::Cursor(_) | HostPayload::TimeReply(_) => continue,
            };
            assert!(range.contains(&payload.as_ptr()));
        }
    }

    #[test]
    fn types_are_classified_by_their_direction_range() {
        for kind in 0..=u8::MAX {
            let mut bytes = vec![0; 64];
            bytes[0] = kind;
            let host = HostDatagram::parse(Bytes::from(bytes.clone()));
            let viewer = ViewerDatagram::parse(Bytes::from(bytes));
            match kind {
                0x10..=0x14 => assert!(host.is_ok(), "{kind:#x}"),
                0x20..=0x2f => assert_eq!(host, Err(DatagramError::WrongDirection(kind))),
                _ => assert_eq!(host, Err(DatagramError::UnknownType(kind))),
            }
            match kind {
                0x20..=0x23 => assert!(viewer.is_ok(), "{kind:#x}"),
                0x10..=0x1f => assert_eq!(viewer, Err(DatagramError::WrongDirection(kind))),
                _ => assert_eq!(viewer, Err(DatagramError::UnknownType(kind))),
            }
        }
    }

    #[test]
    fn empty_datagrams_are_rejected() {
        assert_eq!(HostDatagram::parse(Bytes::new()), Err(DatagramError::Empty));
        assert_eq!(ViewerDatagram::parse(Bytes::new()), Err(DatagramError::Empty));
    }

    fn fixed_part(encoded: &Bytes, payload_len: usize) -> usize {
        encoded.len() - payload_len
    }

    #[test]
    fn every_host_prefix_shorter_than_the_fixed_part_is_truncated() {
        for datagram in host_samples() {
            let encoded = datagram.encode();
            let payload_len = match &datagram.payload {
                HostPayload::Video(video) => video.payload.len(),
                HostPayload::Parity(parity) => parity.payload.len(),
                HostPayload::Audio(audio) => audio.payload.len(),
                HostPayload::Cursor(_) | HostPayload::TimeReply(_) => 0,
            };
            let fixed = fixed_part(&encoded, payload_len);
            for len in 1..fixed {
                assert!(
                    matches!(
                        HostDatagram::parse(encoded.slice(..len)),
                        Err(DatagramError::Truncated { got, .. }) if got == len
                    ),
                    "{datagram:?} cut at {len}"
                );
            }
            assert!(HostDatagram::parse(encoded.slice(..fixed)).is_ok());
        }
    }

    #[test]
    fn every_viewer_prefix_shorter_than_the_datagram_is_truncated() {
        for datagram in viewer_samples() {
            let encoded = datagram.encode();
            for len in 1..encoded.len() {
                assert!(
                    matches!(
                        ViewerDatagram::parse(encoded.slice(..len)),
                        Err(DatagramError::Truncated { got, .. }) if got == len
                    ),
                    "{datagram:?} cut at {len}"
                );
            }
        }
    }

    #[test]
    fn a_count_larger_than_the_body_is_truncated_not_a_panic() {
        let mut feedback = BytesMut::from(
            &ViewerDatagram::Feedback(Feedback {
                base_tseq: 0,
                base_arrival_us: 0,
                arrivals: vec![],
                highest_decodable_frame: 0,
                acked_ltr_frame: 0,
            })
            .encode()[..],
        );
        feedback[2..4].copy_from_slice(&u16::MAX.to_be_bytes());
        assert_eq!(
            ViewerDatagram::parse(feedback.freeze()),
            Err(DatagramError::Truncated {
                kind: 0x21,
                needed: feedback_len(65535),
                got: 24
            })
        );
        let mut nack = BytesMut::from(
            &ViewerDatagram::Nack(Nack {
                epoch: 0,
                frame: 0,
                ranges: vec![],
            })
            .encode()[..],
        );
        nack[8..10].copy_from_slice(&3_u16.to_be_bytes());
        assert_eq!(
            ViewerDatagram::parse(nack.freeze()),
            Err(DatagramError::Truncated {
                kind: 0x22,
                needed: nack_len(3),
                got: 12
            })
        );
    }

    #[test]
    fn lost_arrivals_are_written_as_ffff_and_deltas_never_collide_with_it() {
        let feedback = ViewerDatagram::Feedback(Feedback {
            base_tseq: 0,
            base_arrival_us: 0,
            arrivals: vec![None, Some(u16::MAX)],
            highest_decodable_frame: 0,
            acked_ltr_frame: 0,
        });
        let encoded = feedback.encode();
        assert_eq!(&encoded[16..20], &[0xff, 0xff, 0xff, 0xfe]);
    }

    #[test]
    fn unused_fields_unknown_flags_and_trailing_bytes_are_ignored() {
        let mut bytes = BytesMut::from(&host_samples()[4].encode()[..]);
        bytes[1] = 0x7f;
        bytes.put_slice(b"future");
        let parsed = HostDatagram::parse(bytes.freeze()).unwrap();
        assert_eq!(parsed, host_samples()[4]);
        let mut video = BytesMut::from(&host_samples()[1].encode()[..]);
        video[1] = 0xf0 | FrameFlags::RETRANSMIT.bits();
        let HostPayload::Video(fragment) = HostDatagram::parse(video.freeze()).unwrap().payload else {
            panic!("not video");
        };
        assert!(fragment.header.flags.contains(FrameFlags::RETRANSMIT));
        assert!(!fragment.header.flags.contains(FrameFlags::KEYFRAME));
    }

    #[test]
    fn flags_combine_and_split() {
        let flags = FrameFlags::KEYFRAME | FrameFlags::RETRANSMIT;
        assert_eq!(flags.bits(), 0x03);
        assert!(flags.contains(FrameFlags::KEYFRAME));
        assert!(!flags.contains(FrameFlags::LTR));
        assert_eq!(flags.without(FrameFlags::RETRANSMIT), FrameFlags::KEYFRAME);
        assert!(FrameFlags::RECOVERY.is_entry_point());
        assert!(FrameFlags::KEYFRAME.is_entry_point());
        assert!(!(FrameFlags::LTR | FrameFlags::RETRANSMIT).is_entry_point());
    }
}
