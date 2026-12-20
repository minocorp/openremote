use std::{
    fmt,
    sync::{Arc, Weak},
};

use bytes::Bytes;
use openremote_proto::{StateMachine, frame::Decoder};
use parking_lot::Mutex;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, oneshot},
    time::Instant,
};

use crate::{
    correlator::{Action, Correlator, Event, Incoming},
    envelope::{Envelope, Route},
    error::IpcError,
};

type Waiter<I> = oneshot::Sender<Result<I, IpcError>>;
type Arrival<I> = Result<Incoming<I>, IpcError>;

pub(crate) struct Channel<O, I> {
    shared: Arc<Shared<O, I>>,
}

struct Shared<O, I> {
    correlator: Mutex<Correlator<Waiter<I>, O, I>>,
    writes: Mutex<Option<mpsc::UnboundedSender<Bytes>>>,
    arrivals: mpsc::UnboundedSender<Arrival<I>>,
    opened: Instant,
    _alive: oneshot::Sender<()>,
}

pub(crate) struct Inbound<I> {
    arrivals: mpsc::UnboundedReceiver<Arrival<I>>,
    ended: Option<IpcError>,
}

impl<O: Envelope, I: Envelope> Channel<O, I> {
    pub(crate) fn open<S>(stream: S) -> (Self, Inbound<I>)
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (read_half, write_half) = tokio::io::split(stream);
        let (writes, queued) = mpsc::unbounded_channel();
        let (arrivals, received) = mpsc::unbounded_channel();
        let (alive, dropped) = oneshot::channel();
        let shared = Arc::new(Shared {
            correlator: Mutex::new(Correlator::default()),
            writes: Mutex::new(Some(writes)),
            arrivals,
            opened: Instant::now(),
            _alive: alive,
        });
        tokio::spawn(read_frames(read_half, Arc::downgrade(&shared), dropped));
        tokio::spawn(write_frames(write_half, queued, Arc::downgrade(&shared)));
        (
            Self { shared },
            Inbound {
                arrivals: received,
                ended: None,
            },
        )
    }

    pub(crate) async fn request(&self, message: O) -> Result<I, IpcError> {
        let (waiter, outcome) = oneshot::channel();
        self.shared.apply(Event::Request { message, waiter });
        outcome.await.unwrap_or(Err(IpcError::Closed))
    }

    pub(crate) fn notify(&self, message: O) -> Result<(), IpcError> {
        self.shared.write(message.routed(Route::Notice).to_frame()?)
    }

    pub(crate) fn reply(&self, request_id: u64, message: O) -> Result<(), IpcError> {
        self.shared
            .write(message.routed(Route::Reply(request_id)).to_frame()?)
    }
}

impl<O, I> Clone for Channel<O, I> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<O, I> fmt::Debug for Channel<O, I> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Channel").finish_non_exhaustive()
    }
}

impl<O: Envelope, I: Envelope> Shared<O, I> {
    fn apply(&self, event: Event<Waiter<I>, O, I>) {
        let mut actions = Vec::new();
        self.correlator.lock().handle(self.now_us(), event, &mut actions);
        for action in actions {
            self.execute(action);
        }
    }

    fn execute(&self, action: Action<Waiter<I>, I>) {
        match action {
            Action::Write(frame) => {
                self.write(frame).ok();
            }
            Action::Settle { waiter, outcome } => {
                waiter.send(outcome).ok();
            }
            Action::Deliver(incoming) => {
                self.arrivals.send(Ok(incoming)).ok();
            }
            Action::Finish(reason) => {
                self.writes.lock().take();
                self.arrivals.send(Err(reason)).ok();
            }
        }
    }

    fn write(&self, frame: Bytes) -> Result<(), IpcError> {
        self.writes
            .lock()
            .as_ref()
            .ok_or(IpcError::Closed)?
            .send(frame)
            .map_err(|_| IpcError::Closed)
    }

    fn now_us(&self) -> u64 {
        u64::try_from(self.opened.elapsed().as_micros()).unwrap_or(u64::MAX)
    }
}

impl<I> Inbound<I> {
    pub(crate) async fn next(&mut self) -> Arrival<I> {
        if let Some(reason) = &self.ended {
            return Err(reason.clone());
        }
        let arrival = self.arrivals.recv().await.unwrap_or(Err(IpcError::Closed));
        if let Err(reason) = &arrival {
            self.ended = Some(reason.clone());
        }
        arrival
    }
}

impl<I> fmt::Debug for Inbound<I> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Inbound")
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

async fn read_frames<R, O, I>(reader: R, shared: Weak<Shared<O, I>>, mut dropped: oneshot::Receiver<()>)
where
    R: AsyncRead + Unpin,
    O: Envelope,
    I: Envelope,
{
    let mut frames = FrameReader {
        reader,
        decoder: Decoder::with_limit(I::FRAME_LIMIT),
    };
    loop {
        let received = tokio::select! {
            received = frames.next::<I>() => received,
            _ = &mut dropped => return,
        };
        let Some(shared) = shared.upgrade() else { return };
        match received {
            Ok(message) => shared.apply(Event::Received(message)),
            Err(reason) => return shared.apply(Event::Ended(reason)),
        }
    }
}

async fn write_frames<W, O, I>(
    mut writer: W,
    mut queued: mpsc::UnboundedReceiver<Bytes>,
    shared: Weak<Shared<O, I>>,
) where
    W: AsyncWrite + Unpin,
    O: Envelope,
    I: Envelope,
{
    while let Some(frame) = queued.recv().await {
        if let Err(reason) = write_frame(&mut writer, &frame).await {
            if let Some(shared) = shared.upgrade() {
                shared.apply(Event::Ended(reason));
            }
            return;
        }
    }
    writer.shutdown().await.ok();
}

async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, frame: &[u8]) -> Result<(), IpcError> {
    writer.write_all(frame).await?;
    writer.flush().await?;
    Ok(())
}

struct FrameReader<R> {
    reader: R,
    decoder: Decoder,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    async fn next<I: Envelope>(&mut self) -> Result<I, IpcError> {
        let mut chunk = [0; 16 * 1024];
        loop {
            if let Some(body) = self.decoder.body()? {
                return I::from_body(body);
            }
            match self.reader.read(&mut chunk).await? {
                0 => return Err(IpcError::Closed),
                read => self.decoder.push(&chunk[..read]),
            }
        }
    }
}
