use bytes::{BufMut, Bytes, BytesMut};

const MAGIC: [u8; 4] = *b"ORFS";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameStamp {
    pub epoch: u16,
    pub frame: u32,
    pub keyframe: bool,
}

impl FrameStamp {
    pub const HEADER_LEN: usize = 15;

    pub fn payload(self, len: usize) -> Bytes {
        let len = len.max(Self::HEADER_LEN);
        let mut data = BytesMut::with_capacity(len);
        data.put_slice(&MAGIC);
        data.put_u16(self.epoch);
        data.put_u32(self.frame);
        data.put_u8(u8::from(self.keyframe));
        data.put_u32(u32::try_from(len).unwrap_or(u32::MAX));
        data.extend((Self::HEADER_LEN..len).map(|offset| self.filler(offset)));
        data.freeze()
    }

    pub fn read(data: &[u8]) -> Option<Self> {
        let (magic, rest) = data.split_first_chunk::<4>()?;
        let (epoch, rest) = rest.split_first_chunk::<2>()?;
        let (frame, rest) = rest.split_first_chunk::<4>()?;
        let (&[keyframe], rest) = rest.split_first_chunk::<1>()?;
        let (len, _) = rest.split_first_chunk::<4>()?;
        let stamp = Self {
            epoch: u16::from_be_bytes(*epoch),
            frame: u32::from_be_bytes(*frame),
            keyframe: match keyframe {
                0 => false,
                1 => true,
                _ => return None,
            },
        };
        let intact = *magic == MAGIC
            && usize::try_from(u32::from_be_bytes(*len)).is_ok_and(|len| len == data.len())
            && data
                .iter()
                .enumerate()
                .skip(Self::HEADER_LEN)
                .all(|(offset, &byte)| byte == stamp.filler(offset));
        intact.then_some(stamp)
    }

    fn filler(self, offset: usize) -> u8 {
        let seed = u64::from(self.frame)
            .wrapping_mul(31)
            .wrapping_add(u64::from(self.epoch));
        seed.wrapping_add(offset as u64).to_le_bytes()[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMP: FrameStamp = FrameStamp {
        epoch: 3,
        frame: 1_234,
        keyframe: true,
    };

    #[test]
    fn a_stamped_payload_reads_back_its_epoch_frame_and_keyframe_flag() {
        let data = STAMP.payload(4_000);
        assert_eq!(data.len(), 4_000);
        assert_eq!(FrameStamp::read(&data), Some(STAMP));
    }

    #[test]
    fn a_payload_is_never_shorter_than_its_header() {
        assert_eq!(STAMP.payload(0).len(), FrameStamp::HEADER_LEN);
        assert_eq!(FrameStamp::read(&STAMP.payload(0)), Some(STAMP));
    }

    #[test]
    fn corrupted_truncated_or_foreign_payloads_are_rejected() {
        let data = STAMP.payload(2_000);
        let mut flipped = data.to_vec();
        flipped[1_500] ^= 1;
        assert_eq!(FrameStamp::read(&flipped), None);
        assert_eq!(FrameStamp::read(&data[..1_999]), None);
        assert_eq!(FrameStamp::read(b"not a frame at all"), None);
    }

    #[test]
    fn payloads_of_different_frames_differ_beyond_the_header() {
        let other = FrameStamp {
            frame: 1_235,
            ..STAMP
        };
        assert_ne!(
            STAMP.payload(64)[FrameStamp::HEADER_LEN..],
            other.payload(64)[FrameStamp::HEADER_LEN..]
        );
    }
}
