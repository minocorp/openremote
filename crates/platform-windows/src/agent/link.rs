use bytes::Bytes;
use openremote_ipc::Peer;
use openremote_media::remote::{Link, TransportError};

#[derive(Debug)]
pub(super) struct PeerLink {
    peer: Peer,
}

impl PeerLink {
    pub(super) const fn new(peer: Peer) -> Self {
        Self { peer }
    }
}

impl Link for PeerLink {
    fn call(&self, message: Vec<u8>) -> Result<Vec<u8>, TransportError> {
        futures::executor::block_on(self.peer.call(Bytes::from(message)))
            .map(Vec::from)
            .map_err(|_| TransportError::Disconnected)
    }

    fn post(&self, message: Vec<u8>) {
        self.peer.post(Bytes::from(message)).ok();
    }
}
