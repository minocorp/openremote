use std::{
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use openremote_media::{AudioOutput, AudioOutputFactory, CallError};
use windows::Win32::{
    Foundation::HANDLE,
    Media::Audio::{IAudioClient, IAudioRenderClient},
};

use super::{
    endpoints::Endpoints,
    pcm::FRAME_BYTES,
    queue::PlaybackQueue,
    stream::{Running, Stream, auto_reset_event},
};
use crate::{
    error::{OsContext, WindowsError},
    win::handle::OwnedHandle,
};

const BUFFER_HNS: i64 = 400_000;

#[derive(Debug, Default, Clone, Copy)]
pub struct WasapiOutputFactory(());

impl WasapiOutputFactory {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AudioOutputFactory for WasapiOutputFactory {
    fn open(&self) -> Result<Box<dyn AudioOutput>, CallError> {
        let queue = Arc::new(Mutex::new(PlaybackQueue::default()));
        let shared = Arc::clone(&queue);
        let running = Running::spawn("openremote-audio-output", move |endpoints| {
            RenderStream::open(endpoints, shared)
        })?;
        Ok(Box::new(WasapiOutput {
            queue,
            _running: running,
        }))
    }
}

#[derive(Debug)]
struct WasapiOutput {
    queue: Arc<Mutex<PlaybackQueue>>,
    _running: Running,
}

impl AudioOutput for WasapiOutput {
    fn play(&mut self, samples: &[f32]) {
        lock(&self.queue).push(samples);
    }
}

struct RenderStream {
    endpoints: Endpoints,
    ready: OwnedHandle,
    queue: Arc<Mutex<PlaybackQueue>>,
    speaker: Option<Speaker>,
}

impl RenderStream {
    fn open(endpoints: Endpoints, queue: Arc<Mutex<PlaybackQueue>>) -> Result<Self, WindowsError> {
        let ready = auto_reset_event()?;
        let speaker = Speaker::open(&endpoints, &ready)?;
        Ok(Self {
            endpoints,
            ready,
            queue,
            speaker: Some(speaker),
        })
    }
}

impl Stream for RenderStream {
    fn ready(&self) -> HANDLE {
        self.ready.get()
    }

    fn service(&mut self) {
        let Some(speaker) = &self.speaker else {
            return;
        };
        if let Err(error) = speaker.feed(&self.queue) {
            tracing::warn!(%error, "audio output stopped");
            self.speaker = None;
        }
    }

    fn reopen(&mut self) {
        self.speaker = None;
        match Speaker::open(&self.endpoints, &self.ready) {
            Ok(speaker) => self.speaker = Some(speaker),
            Err(error) => tracing::warn!(%error, "could not reopen audio output"),
        }
    }
}

impl fmt::Debug for RenderStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderStream")
            .field("open", &self.speaker.is_some())
            .finish_non_exhaustive()
    }
}

struct Speaker {
    client: IAudioClient,
    render: IAudioRenderClient,
    buffer_frames: u32,
}

impl Speaker {
    fn open(endpoints: &Endpoints, ready: &OwnedHandle) -> Result<Self, WindowsError> {
        let client = endpoints.open_default(0, BUFFER_HNS, ready)?;
        let render = unsafe { client.GetService::<IAudioRenderClient>() }.os("IAudioClient::GetService")?;
        let buffer_frames = unsafe { client.GetBufferSize() }.os("IAudioClient::GetBufferSize")?;
        unsafe { client.Start() }.os("IAudioClient::Start")?;
        Ok(Self {
            client,
            render,
            buffer_frames,
        })
    }

    fn feed(&self, queue: &Mutex<PlaybackQueue>) -> Result<(), WindowsError> {
        let padding = unsafe { self.client.GetCurrentPadding() }.os("IAudioClient::GetCurrentPadding")?;
        let mut queue = lock(queue);
        let free = self.buffer_frames.saturating_sub(padding) as usize;
        let frames = queue.queued_frames().min(free);
        if frames == 0 {
            return Ok(());
        }
        let count = u32::try_from(frames).map_err(|_| WindowsError::Unavailable("an audio buffer"))?;
        let data = unsafe { self.render.GetBuffer(count) }.os("IAudioRenderClient::GetBuffer")?;
        let len = frames * usize::from(FRAME_BYTES);
        queue.fill(unsafe { std::slice::from_raw_parts_mut(data, len) });
        unsafe { self.render.ReleaseBuffer(count, 0) }.os("IAudioRenderClient::ReleaseBuffer")
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        unsafe { self.client.Stop() }.ok();
    }
}

fn lock(queue: &Mutex<PlaybackQueue>) -> MutexGuard<'_, PlaybackQueue> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}
