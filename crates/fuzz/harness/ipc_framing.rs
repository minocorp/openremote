use std::future::{Future, ready};

use arbitrary::{Arbitrary, Unstructured};
use bytes::Bytes;
use openremote_ipc::{Access, Caller, Client, Connection, Peer, Refusal};
use openremote_proto::ipc::{Done, GetDiagnostics, app_message, hostd_message};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

const PIPE_BYTES: usize = 1 << 16;

#[derive(Debug, Arbitrary)]
enum Listener {
    App,
    Daemon,
    MediaPeer,
}

#[derive(Debug, Arbitrary)]
struct Input<'a> {
    listener: Listener,
    cuts: Vec<u8>,
    bytes: &'a [u8],
}

#[derive(Debug)]
struct Anyone;

impl Caller for Anyone {
    fn authorize(&self, _: Access) -> impl Future<Output = Result<(), Refusal>> + Send {
        ready(Ok(()))
    }
}

async fn send_from_the_far_end(far: DuplexStream, cuts: Vec<u8>, bytes: Vec<u8>) {
    let (mut replies, mut writer) = tokio::io::split(far);
    tokio::spawn(async move {
        let mut sink = Vec::new();
        let _ = replies.read_to_end(&mut sink).await;
    });
    let mut rest = bytes.as_slice();
    for cut in cuts {
        let (chunk, after) = rest.split_at(usize::from(cut).min(rest.len()));
        if writer.write_all(chunk).await.is_err() {
            return;
        }
        rest = after;
    }
    let _ = writer.write_all(rest).await;
    let _ = writer.shutdown().await;
}

async fn app(near: DuplexStream) {
    let (client, mut events) = Client::open(near);
    let request = client.request(app_message::Msg::GetDiagnostics(GetDiagnostics {}));
    let events = async { while events.next().await.is_some() {} };
    let _ = tokio::join!(request, events);
}

async fn daemon(near: DuplexStream) {
    let connection = Connection::open(near, Anyone);
    let _ = connection
        .serve(|_| ready(hostd_message::Msg::Done(Done::default())))
        .await;
}

async fn media_peer(near: DuplexStream) {
    let (peer, inbox) = Peer::open(near);
    let call = peer.call(Bytes::from_static(b"roots"));
    let _ = tokio::join!(call, inbox.serve(ready));
}

pub(crate) fn run(data: &[u8]) {
    let Ok(input) = Input::arbitrary_take_rest(Unstructured::new(data)) else {
        return;
    };
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(async move {
        let (near, far) = tokio::io::duplex(PIPE_BYTES);
        tokio::spawn(send_from_the_far_end(far, input.cuts, input.bytes.to_vec()));
        match input.listener {
            Listener::App => app(near).await,
            Listener::Daemon => daemon(near).await,
            Listener::MediaPeer => media_peer(near).await,
        }
    });
}
