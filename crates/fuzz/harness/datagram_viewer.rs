use bytes::Bytes;
use openremote_proto::datagram::ViewerDatagram;

pub(crate) fn run(data: &[u8]) {
    if let Ok(datagram) = ViewerDatagram::parse(Bytes::copy_from_slice(data)) {
        let encoded = datagram.encode();
        assert_eq!(encoded.len(), datagram.encoded_len());
        assert_eq!(ViewerDatagram::parse(encoded), Ok(datagram));
    }
}
