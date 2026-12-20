use bytes::{Buf, BufMut, Bytes, BytesMut};
use prost::Message;

pub const MAX_MESSAGE: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    #[error("message length {0} exceeds the frame limit")]
    TooLarge(usize),
    #[error("malformed length prefix")]
    BadLength,
    #[error("malformed message: {0}")]
    Decode(#[from] prost::DecodeError),
}

pub fn encode<M: Message>(message: &M) -> Result<Bytes, FrameError> {
    let len = message.encoded_len();
    let mut buf = prefixed(len, MAX_MESSAGE)?;
    message.encode_raw(&mut buf);
    Ok(buf.freeze())
}

pub fn encode_raw(body: &[u8]) -> Result<Bytes, FrameError> {
    encode_raw_within(body, MAX_MESSAGE)
}

pub fn encode_raw_within(body: &[u8], limit: usize) -> Result<Bytes, FrameError> {
    let mut buf = prefixed(body.len(), limit)?;
    buf.put_slice(body);
    Ok(buf.freeze())
}

fn prefixed(len: usize, limit: usize) -> Result<BytesMut, FrameError> {
    if len > limit {
        return Err(FrameError::TooLarge(len));
    }
    let mut buf = BytesMut::with_capacity(prost::length_delimiter_len(len) + len);
    prost::encoding::encode_varint(len as u64, &mut buf);
    Ok(buf)
}

#[derive(Debug)]
pub struct Decoder {
    buffer: BytesMut,
    limit: usize,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::with_limit(MAX_MESSAGE)
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_limit(limit: usize) -> Self {
        Self {
            buffer: BytesMut::new(),
            limit,
        }
    }

    pub fn push(&mut self, data: &[u8]) {
        self.buffer.put_slice(data);
    }

    pub fn buffered(&self) -> usize {
        self.buffer.len()
    }

    pub fn message<M: Message + Default>(&mut self) -> Result<Option<M>, FrameError> {
        self.body()?.map(M::decode).transpose().map_err(FrameError::from)
    }

    pub fn body(&mut self) -> Result<Option<Bytes>, FrameError> {
        let Some((prefix, len)) = peek_length(&self.buffer)? else {
            return Ok(None);
        };
        if len > self.limit {
            return Err(FrameError::TooLarge(len));
        }
        if self.buffer.len() < prefix + len {
            return Ok(None);
        }
        self.buffer.advance(prefix);
        Ok(Some(self.buffer.split_to(len).freeze()))
    }

    pub fn take_remaining(&mut self) -> Bytes {
        self.buffer.split().freeze()
    }
}

fn peek_length(buffer: &[u8]) -> Result<Option<(usize, usize)>, FrameError> {
    let mut value: u64 = 0;
    for (index, byte) in buffer.iter().take(10).enumerate() {
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            let len = usize::try_from(value).map_err(|_| FrameError::BadLength)?;
            return Ok(Some((index + 1, len)));
        }
    }
    if buffer.len() >= 10 {
        Err(FrameError::BadLength)
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{ClientMessage, Goodbye, client_message::Msg};

    fn goodbye() -> ClientMessage {
        ClientMessage {
            msg: Some(Msg::Goodbye(Goodbye {})),
        }
    }

    #[test]
    fn round_trips_across_split_reads() {
        let mut bytes = encode(&goodbye()).unwrap().to_vec();
        bytes.extend_from_slice(&encode(&goodbye()).unwrap());
        let mut decoder = Decoder::new();
        for byte in bytes {
            decoder.push(&[byte]);
        }
        assert_eq!(decoder.message::<ClientMessage>().unwrap(), Some(goodbye()));
        assert_eq!(decoder.message::<ClientMessage>().unwrap(), Some(goodbye()));
        assert_eq!(decoder.message::<ClientMessage>().unwrap(), None);
    }

    #[test]
    fn waits_for_a_whole_message() {
        let bytes = encode(&goodbye()).unwrap();
        let mut decoder = Decoder::new();
        decoder.push(&bytes[..1]);
        assert_eq!(decoder.message::<ClientMessage>().unwrap(), None);
        decoder.push(&bytes[1..]);
        assert_eq!(decoder.message::<ClientMessage>().unwrap(), Some(goodbye()));
    }

    #[test]
    fn rejects_oversized_lengths_before_buffering_them() {
        let mut decoder = Decoder::new();
        let mut prefix = BytesMut::new();
        prost::encoding::encode_varint((MAX_MESSAGE + 1) as u64, &mut prefix);
        decoder.push(&prefix);
        assert_eq!(
            decoder.message::<ClientMessage>(),
            Err(FrameError::TooLarge(MAX_MESSAGE + 1))
        );
    }

    #[test]
    fn a_raised_limit_lets_longer_bodies_through_both_ways() {
        let body = vec![7; MAX_MESSAGE + 1];
        assert_eq!(encode_raw(&body), Err(FrameError::TooLarge(MAX_MESSAGE + 1)));
        let frame = encode_raw_within(&body, 2 * MAX_MESSAGE).unwrap();
        let mut raised = Decoder::with_limit(2 * MAX_MESSAGE);
        raised.push(&frame);
        assert_eq!(raised.body().unwrap().as_deref(), Some(&body[..]));
        let mut default = Decoder::new();
        default.push(&frame);
        assert_eq!(default.body(), Err(FrameError::TooLarge(MAX_MESSAGE + 1)));
    }

    #[test]
    fn rejects_endless_varints() {
        let mut decoder = Decoder::new();
        decoder.push(&[0xff; 10]);
        assert_eq!(decoder.message::<ClientMessage>(), Err(FrameError::BadLength));
    }
}
