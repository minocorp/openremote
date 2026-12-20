use bytes::Bytes;
use openremote_proto::datagram::HostDatagram;

pub(crate) fn run(data: &[u8]) {
    if let Ok(datagram) = HostDatagram::parse(Bytes::copy_from_slice(data)) {
        let encoded = datagram.encode();
        assert_eq!(encoded.len(), datagram.encoded_len());
        assert_eq!(HostDatagram::parse(encoded), Ok(datagram));
    }
}
