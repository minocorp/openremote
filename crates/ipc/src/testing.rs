use std::{
    future::{Future, ready},
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use openremote_proto::{
    Message,
    frame::{self, Decoder},
    ipc::{Diagnostics, Done, HostStatus, hostd_message},
};
use parking_lot::Mutex;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex},
    sync::mpsc,
};

use crate::transport::{Access, Caller, IpcListener, IpcTransport, Refusal};

pub(crate) fn diagnostics(text: &str) -> hostd_message::Msg {
    hostd_message::Msg::Diagnostics(Diagnostics {
        text: text.to_owned(),
    })
}

pub(crate) fn status(enabled: bool) -> hostd_message::Msg {
    hostd_message::Msg::Status(HostStatus {
        enabled,
        ..HostStatus::default()
    })
}

pub(crate) fn done() -> hostd_message::Msg {
    hostd_message::Msg::Done(Done {})
}

pub(crate) struct RawPeer {
    stream: DuplexStream,
    decoder: Decoder,
}

impl RawPeer {
    pub(crate) fn new(stream: DuplexStream) -> Self {
        Self {
            stream,
            decoder: Decoder::new(),
        }
    }

    pub(crate) async fn read<M: Message + Default>(&mut self) -> M {
        loop {
            if let Some(message) = self.decoder.message::<M>().unwrap() {
                return message;
            }
            let mut chunk = [0; 256];
            let read = self.stream.read(&mut chunk).await.unwrap();
            assert_ne!(read, 0, "the other side closed");
            self.decoder.push(&chunk[..read]);
        }
    }

    pub(crate) async fn write<M: Message>(&mut self, message: &M) {
        self.stream
            .write_all(&frame::encode(message).unwrap())
            .await
            .unwrap();
    }

    pub(crate) async fn write_length_prefix(&mut self, length: usize) {
        let mut prefix = Vec::new();
        prost::encoding::encode_varint(length as u64, &mut prefix);
        self.stream.write_all(&prefix).await.unwrap();
    }

    pub(crate) async fn closed(&mut self) -> bool {
        let mut chunk = [0; 1];
        self.stream.read(&mut chunk).await.unwrap() == 0
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Verdicts {
    observe: Result<(), Refusal>,
    manage: Result<(), Refusal>,
}

impl Verdicts {
    pub(crate) fn everything() -> Self {
        Self {
            observe: Ok(()),
            manage: Ok(()),
        }
    }

    pub(crate) fn observe_only(refusal: Refusal) -> Self {
        Self {
            observe: Ok(()),
            manage: Err(refusal),
        }
    }

    pub(crate) fn nothing(refusal: Refusal) -> Self {
        Self {
            observe: Err(refusal),
            manage: Err(refusal),
        }
    }
}

impl Caller for Verdicts {
    fn authorize(&self, access: Access) -> impl Future<Output = Result<(), Refusal>> + Send {
        ready(match access {
            Access::Observe => self.observe,
            Access::Manage => self.manage,
        })
    }
}

pub(crate) struct FakeTransport {
    verdicts: Verdicts,
    listening: AtomicBool,
    dialled: mpsc::UnboundedSender<DuplexStream>,
    answered: Arc<Mutex<mpsc::UnboundedReceiver<DuplexStream>>>,
}

pub(crate) struct FakeListener {
    verdicts: Verdicts,
    answered: Arc<Mutex<mpsc::UnboundedReceiver<DuplexStream>>>,
}

impl FakeTransport {
    pub(crate) fn new(verdicts: Verdicts) -> Self {
        let (dialled, answered) = mpsc::unbounded_channel();
        Self {
            verdicts,
            listening: AtomicBool::new(false),
            dialled,
            answered: Arc::new(Mutex::new(answered)),
        }
    }

    pub(crate) fn far_end(&self) -> DuplexStream {
        self.answered.lock().try_recv().unwrap()
    }
}

impl IpcTransport for FakeTransport {
    type Stream = DuplexStream;
    type Listener = FakeListener;

    fn listen(&self) -> impl Future<Output = io::Result<FakeListener>> + Send {
        let listener = if self.listening.swap(true, Ordering::SeqCst) {
            Err(io::ErrorKind::AddrInUse.into())
        } else {
            Ok(FakeListener {
                verdicts: self.verdicts,
                answered: Arc::clone(&self.answered),
            })
        };
        ready(listener)
    }

    fn connect(&self) -> impl Future<Output = io::Result<DuplexStream>> + Send {
        let (near, far) = duplex(64);
        let dialled = self.dialled.send(far).map(|()| near);
        ready(dialled.map_err(|_| io::Error::from(io::ErrorKind::ConnectionRefused)))
    }
}

impl IpcListener for FakeListener {
    type Stream = DuplexStream;
    type Caller = Verdicts;

    fn accept(&mut self) -> impl Future<Output = io::Result<(DuplexStream, Verdicts)>> + Send {
        let answered = self.answered.lock().try_recv().map(|far| (far, self.verdicts));
        ready(answered.map_err(|_| io::Error::from(io::ErrorKind::WouldBlock)))
    }
}
