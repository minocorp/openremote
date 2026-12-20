use bytes::Bytes;
use openremote_proto::datagram::{
    FIRST_FRAGMENT_HEADER_LEN, FragmentHeader, FrameFlags, FrameTiming, ParityFragment, VideoFragment,
};

use crate::fec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingFrame {
    pub epoch: u16,
    pub frame: u32,
    pub flags: FrameFlags,
    pub capture_us: u64,
    pub data: Bytes,
}

pub(crate) fn payload_len(max_datagram_size: usize) -> usize {
    max_datagram_size.saturating_sub(FIRST_FRAGMENT_HEADER_LEN) & !1
}

pub(crate) fn split(frame: &OutgoingFrame, max_datagram_size: usize) -> Option<Vec<VideoFragment>> {
    let size = payload_len(max_datagram_size);
    if size == 0 {
        return None;
    }
    let count = u16::try_from(frame.data.len().div_ceil(size).max(1)).ok()?;
    let flags = frame.flags.without(FrameFlags::RETRANSMIT);
    let fragments = (0..count)
        .map(|frag| {
            let start = usize::from(frag) * size;
            let end = (start + size).min(frame.data.len());
            VideoFragment {
                header: FragmentHeader {
                    flags,
                    epoch: frame.epoch,
                    frame: frame.frame,
                    frag,
                    count,
                },
                timing: (frag == 0).then_some(FrameTiming {
                    capture_us: frame.capture_us,
                    host_us: 0,
                }),
                payload: frame.data.slice(start..end),
            }
        })
        .collect();
    Some(fragments)
}

pub(crate) fn parity(fragments: &[VideoFragment]) -> Vec<ParityFragment> {
    let Some(first) = fragments.first() else {
        return Vec::new();
    };
    let payloads: Vec<Bytes> = fragments
        .iter()
        .map(|fragment| fragment.payload.clone())
        .collect();
    fec::encode(&payloads)
        .unwrap_or_default()
        .into_iter()
        .zip(0_u16..)
        .map(|(payload, frag)| ParityFragment {
            header: FragmentHeader { frag, ..first.header },
            payload,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use openremote_proto::datagram::{HostDatagram, HostPayload};

    use super::*;

    const MAX: usize = 1190;

    fn frame(len: usize) -> OutgoingFrame {
        OutgoingFrame {
            epoch: 3,
            frame: 9,
            flags: FrameFlags::KEYFRAME | FrameFlags::RETRANSMIT,
            capture_us: 1_000,
            data: Bytes::from(
                (0..len)
                    .map(|i| u8::try_from(i % 251).unwrap())
                    .collect::<Vec<u8>>(),
            ),
        }
    }

    #[test]
    fn every_fragment_but_the_last_carries_the_same_even_payload() {
        let fragments = split(&frame(5000), MAX).unwrap();
        let size = payload_len(MAX);
        assert_eq!(size, 1162);
        assert_eq!(fragments.len(), 5);
        for fragment in &fragments[..4] {
            assert_eq!(fragment.payload.len(), size);
        }
        assert_eq!(fragments[4].payload.len(), 5000 - 4 * size);
    }

    #[test]
    fn fragments_rejoin_into_the_frame_and_fit_the_datagram_limit() {
        let source = frame(5000);
        let fragments = split(&source, MAX).unwrap();
        let joined: Vec<u8> = fragments
            .iter()
            .flat_map(|fragment| fragment.payload.to_vec())
            .collect();
        assert_eq!(joined, source.data.to_vec());
        for fragment in fragments {
            let datagram = HostDatagram {
                tseq: 0,
                payload: HostPayload::Video(fragment),
            };
            assert!(datagram.encoded_len() <= MAX);
        }
    }

    #[test]
    fn headers_number_fragments_and_only_the_first_has_timing() {
        let fragments = split(&frame(3000), MAX).unwrap();
        for (index, fragment) in fragments.iter().enumerate() {
            assert_eq!(usize::from(fragment.header.frag), index);
            assert_eq!(fragment.header.count, 3);
            assert_eq!((fragment.header.epoch, fragment.header.frame), (3, 9));
            assert_eq!(fragment.header.flags, FrameFlags::KEYFRAME);
            assert_eq!(fragment.timing.is_some(), index == 0);
        }
        assert_eq!(
            fragments[0].timing,
            Some(FrameTiming {
                capture_us: 1_000,
                host_us: 0
            })
        );
    }

    #[test]
    fn an_empty_frame_is_one_empty_fragment() {
        let fragments = split(&frame(0), MAX).unwrap();
        assert_eq!(fragments.len(), 1);
        assert!(fragments[0].payload.is_empty());
    }

    #[test]
    fn a_frame_needing_more_than_65535_fragments_is_refused() {
        assert!(split(&frame(65_536 * 2), FIRST_FRAGMENT_HEADER_LEN + 2).is_none());
        assert!(split(&frame(65_535 * 2), FIRST_FRAGMENT_HEADER_LEN + 2).is_some());
        assert!(split(&frame(10), FIRST_FRAGMENT_HEADER_LEN + 1).is_none());
    }

    #[test]
    fn parity_describes_itself_and_fits_the_datagram_limit() {
        let fragments = split(&frame(12 * 1162), MAX).unwrap();
        let parity = parity(&fragments);
        assert_eq!(parity.len(), 2);
        for (index, fragment) in parity.into_iter().enumerate() {
            assert_eq!(usize::from(fragment.header.frag), index);
            assert_eq!(fragment.header.count, 12);
            assert_eq!(fragment.payload.len(), 1162);
            let datagram = HostDatagram {
                tseq: 0,
                payload: HostPayload::Parity(fragment),
            };
            assert!(datagram.encoded_len() <= MAX);
        }
    }
}
