use bytes::Bytes;
use openremote_ipc::{IpcError, Peer, PeerInbox};
use openremote_media::remote::{Endpoint, Handle, Link, TransportError};
use tokio::runtime::Handle as RuntimeHandle;

#[derive(Debug, Clone)]
pub struct PeerLink {
    peer: Peer,
    runtime: RuntimeHandle,
}

impl PeerLink {
    pub fn new(peer: Peer, runtime: RuntimeHandle) -> Self {
        Self { peer, runtime }
    }
}

impl Link for PeerLink {
    fn call(&self, message: Vec<u8>) -> Result<Vec<u8>, TransportError> {
        self.runtime
            .block_on(self.peer.call(Bytes::from(message)))
            .map(|reply| reply.to_vec())
            .map_err(|_| TransportError::Disconnected)
    }

    fn post(&self, message: Vec<u8>) {
        let _ = self.peer.post(Bytes::from(message));
    }
}

pub async fn answer(inbox: PeerInbox, endpoint: Endpoint, roots: Vec<Handle>) -> Result<(), IpcError> {
    let directory = Bytes::from(postcard::to_stdvec(&roots).unwrap_or_default());
    inbox
        .serve(move |request| {
            let endpoint = endpoint.clone();
            let directory = directory.clone();
            async move {
                if request.is_empty() {
                    return directory;
                }
                tokio::task::spawn_blocking(move || endpoint.serve(&request))
                    .await
                    .map_or_else(|_| Bytes::new(), Bytes::from)
            }
        })
        .await
}

pub async fn roots(peer: &Peer) -> Result<Vec<Handle>, TransportError> {
    let reply = peer
        .call(Bytes::new())
        .await
        .map_err(|_| TransportError::Disconnected)?;
    postcard::from_bytes(&reply).map_err(|_| TransportError::Malformed)
}
