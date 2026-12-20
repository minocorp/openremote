use std::io;

use openremote_integration::{PeerLink, answer, export_fakes};
use openremote_ipc::Peer;
use openremote_media::remote::Endpoint;

fn main() -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(async {
        let (peer, inbox) = Peer::open(tokio::io::join(tokio::io::stdin(), tokio::io::stdout()));
        let endpoint = Endpoint::new(PeerLink::new(peer, tokio::runtime::Handle::current()));
        let roots = export_fakes(&endpoint).handles();
        answer(inbox, endpoint, roots).await.map_err(io::Error::other)
    })
}
