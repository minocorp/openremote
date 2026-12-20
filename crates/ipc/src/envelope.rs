use bytes::{Buf, BufMut, Bytes, BytesMut};
use openremote_proto::{
    Message,
    frame::{self, FrameError, MAX_MESSAGE},
    ipc::{AppMessage, HostdMessage},
};
use prost::encoding::{decode_varint, encode_varint};

use crate::error::IpcError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Request(u64),
    Reply(u64),
    Notice,
}

impl Route {
    fn request_id(self) -> u64 {
        match self {
            Self::Request(request_id) | Self::Reply(request_id) => request_id,
            Self::Notice => 0,
        }
    }
}

pub(crate) const PEER_FRAME_LIMIT: usize = 64 << 20;

pub(crate) trait Envelope: Sized + Send + 'static {
    const FRAME_LIMIT: usize = MAX_MESSAGE;

    fn route(&self) -> Route;

    fn routed(self, route: Route) -> Self;

    fn to_frame(&self) -> Result<Bytes, IpcError>;

    fn from_body(body: Bytes) -> Result<Self, IpcError>;
}

impl Envelope for AppMessage {
    fn route(&self) -> Route {
        if self.request_id == 0 {
            Route::Notice
        } else {
            Route::Request(self.request_id)
        }
    }

    fn routed(self, route: Route) -> Self {
        Self {
            request_id: route.request_id(),
            ..self
        }
    }

    fn to_frame(&self) -> Result<Bytes, IpcError> {
        Ok(frame::encode(self)?)
    }

    fn from_body(body: Bytes) -> Result<Self, IpcError> {
        Ok(<Self as Message>::decode(body).map_err(FrameError::from)?)
    }
}

impl Envelope for HostdMessage {
    fn route(&self) -> Route {
        if self.request_id == 0 {
            Route::Notice
        } else {
            Route::Reply(self.request_id)
        }
    }

    fn routed(self, route: Route) -> Self {
        Self {
            request_id: route.request_id(),
            ..self
        }
    }

    fn to_frame(&self) -> Result<Bytes, IpcError> {
        Ok(frame::encode(self)?)
    }

    fn from_body(body: Bytes) -> Result<Self, IpcError> {
        Ok(<Self as Message>::decode(body).map_err(FrameError::from)?)
    }
}

const CALL: u8 = 0;
const REPLY: u8 = 1;
const POST: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Packet {
    route: Route,
    body: Bytes,
}

impl Packet {
    pub(crate) fn new(body: Bytes) -> Self {
        Self {
            route: Route::Notice,
            body,
        }
    }

    pub(crate) fn into_body(self) -> Bytes {
        self.body
    }
}

impl Envelope for Packet {
    const FRAME_LIMIT: usize = PEER_FRAME_LIMIT;

    fn route(&self) -> Route {
        self.route
    }

    fn routed(self, route: Route) -> Self {
        Self { route, ..self }
    }

    fn to_frame(&self) -> Result<Bytes, IpcError> {
        let mut packet = BytesMut::with_capacity(1 + 10 + self.body.len());
        match self.route {
            Route::Request(request_id) => {
                packet.put_u8(CALL);
                encode_varint(request_id, &mut packet);
            }
            Route::Reply(request_id) => {
                packet.put_u8(REPLY);
                encode_varint(request_id, &mut packet);
            }
            Route::Notice => packet.put_u8(POST),
        }
        packet.put_slice(&self.body);
        Ok(frame::encode_raw_within(&packet, Self::FRAME_LIMIT)?)
    }

    fn from_body(mut body: Bytes) -> Result<Self, IpcError> {
        let tag = body.try_get_u8().map_err(|_| IpcError::Malformed)?;
        let route = match tag {
            CALL => Route::Request(decode_varint(&mut body).map_err(|_| IpcError::Malformed)?),
            REPLY => Route::Reply(decode_varint(&mut body).map_err(|_| IpcError::Malformed)?),
            POST => Route::Notice,
            _ => return Err(IpcError::Malformed),
        };
        Ok(Self { route, body })
    }
}

#[cfg(test)]
mod tests {
    use openremote_proto::{
        frame::{Decoder, MAX_MESSAGE},
        ipc::{Done, GetDiagnostics, app_message, hostd_message},
    };

    use super::*;

    fn body_of(frame: &Bytes) -> Bytes {
        let mut decoder = Decoder::new();
        decoder.push(frame);
        decoder.body().unwrap().unwrap()
    }

    fn round_trip<E: Envelope>(envelope: &E) -> E {
        E::from_body(body_of(&envelope.to_frame().unwrap())).unwrap()
    }

    #[test]
    fn app_messages_are_requests_unless_their_id_is_zero() {
        let message = AppMessage {
            request_id: 0,
            msg: Some(app_message::Msg::GetDiagnostics(GetDiagnostics {})),
        };
        assert_eq!(message.route(), Route::Notice);
        let stamped = message.routed(Route::Request(7));
        assert_eq!(stamped.request_id, 7);
        assert_eq!(round_trip(&stamped).route(), Route::Request(7));
    }

    #[test]
    fn hostd_messages_are_replies_unless_their_id_is_zero() {
        let message = HostdMessage {
            request_id: 0,
            msg: Some(hostd_message::Msg::Done(Done::default())),
        };
        assert_eq!(message.route(), Route::Notice);
        let stamped = message.routed(Route::Reply(9));
        assert_eq!(stamped.request_id, 9);
        assert_eq!(round_trip(&stamped).route(), Route::Reply(9));
        assert_eq!(stamped.routed(Route::Notice).request_id, 0);
    }

    #[test]
    fn packets_keep_their_route_and_body_across_the_frame() {
        for route in [Route::Request(1), Route::Reply(u64::MAX), Route::Notice] {
            let packet = Packet::new(Bytes::from_static(b"postcard body")).routed(route);
            assert_eq!(round_trip(&packet), packet);
        }
    }

    #[test]
    fn an_empty_body_is_a_valid_packet() {
        let packet = Packet::new(Bytes::new()).routed(Route::Reply(3));
        assert_eq!(round_trip(&packet), packet);
    }

    #[test]
    fn malformed_packets_are_rejected() {
        let cases: [&[u8]; 4] = [
            &[],
            &[9],
            &[CALL],
            &[REPLY, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
        ];
        for bytes in cases {
            assert_eq!(
                Packet::from_body(Bytes::copy_from_slice(bytes)),
                Err(IpcError::Malformed),
                "{bytes:?}"
            );
        }
    }

    #[test]
    fn a_packet_may_be_larger_than_a_protocol_message() {
        let packet = Packet::new(Bytes::from(vec![0; MAX_MESSAGE])).routed(Route::Notice);
        let mut decoder = Decoder::with_limit(Packet::FRAME_LIMIT);
        decoder.push(&packet.to_frame().unwrap());
        assert_eq!(Packet::from_body(decoder.body().unwrap().unwrap()), Ok(packet));
        assert_eq!(AppMessage::FRAME_LIMIT, MAX_MESSAGE);
        assert_eq!(HostdMessage::FRAME_LIMIT, MAX_MESSAGE);
    }

    #[test]
    fn a_packet_over_the_peer_frame_limit_is_refused() {
        let packet = Packet::new(Bytes::from(vec![0; PEER_FRAME_LIMIT])).routed(Route::Notice);
        assert_eq!(
            packet.to_frame(),
            Err(IpcError::Frame(FrameError::TooLarge(PEER_FRAME_LIMIT + 1)))
        );
    }

    #[test]
    fn a_message_that_is_not_protobuf_is_rejected() {
        assert!(matches!(
            AppMessage::from_body(Bytes::from_static(&[0xff, 0xff])),
            Err(IpcError::Frame(_))
        ));
    }
}
