use arbitrary::{Arbitrary, Unstructured};
use bytes::Bytes;
use openremote_proto::frame::{self, Decoder, FrameError};
use openremote_proto::{Message, wire};

const LIMIT: usize = 4_096;

#[derive(Debug, Arbitrary)]
struct Stream<'a> {
    cuts: Vec<u8>,
    bytes: &'a [u8],
}

#[derive(Debug, PartialEq)]
struct Decoded {
    bodies: Vec<Bytes>,
    failure: Option<FrameError>,
    remaining: Bytes,
}

fn decode<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> Decoded {
    let mut decoder = Decoder::with_limit(LIMIT);
    let mut bodies = Vec::new();
    for chunk in chunks {
        decoder.push(chunk);
        loop {
            match decoder.body() {
                Ok(Some(body)) => bodies.push(body),
                Ok(None) => break,
                Err(failure) => {
                    return Decoded {
                        bodies,
                        failure: Some(failure),
                        remaining: Bytes::new(),
                    };
                }
            }
        }
    }
    Decoded {
        bodies,
        failure: None,
        remaining: decoder.take_remaining(),
    }
}

fn chunked<'a>(cuts: &[u8], mut bytes: &'a [u8]) -> Vec<&'a [u8]> {
    let mut chunks = Vec::new();
    for &cut in cuts {
        let (chunk, rest) = bytes.split_at(usize::from(cut).min(bytes.len()));
        chunks.push(chunk);
        bytes = rest;
    }
    chunks.push(bytes);
    chunks
}

fn survives_a_round_trip<M: Message + Default + PartialEq + std::fmt::Debug>(body: &Bytes) {
    if let Ok(message) = M::decode(body.clone()) {
        let mut decoder = Decoder::new();
        decoder.push(&frame::encode(&message).unwrap());
        assert_eq!(decoder.message::<M>(), Ok(Some(message)));
    }
}

pub(crate) fn run(data: &[u8]) {
    let Ok(stream) = Stream::arbitrary_take_rest(Unstructured::new(data)) else {
        return;
    };
    let whole = decode([stream.bytes]);
    assert_eq!(decode(chunked(&stream.cuts, stream.bytes)), whole);
    for body in &whole.bodies {
        survives_a_round_trip::<wire::ClientMessage>(body);
        survives_a_round_trip::<wire::ServerMessage>(body);
    }
}
