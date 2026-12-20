use std::fmt;

use openremote_media::{AudioBackend, AudioSink, CallError};
use windows::Win32::{
    Foundation::HANDLE,
    Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_STREAMFLAGS_LOOPBACK,
        IAudioCaptureClient, IAudioClient,
    },
};

use super::{
    chunker::{Chunker, Packet},
    endpoints::Endpoints,
    pcm::{FRAME_BYTES, decode_into},
    stream::{Running, Stream, auto_reset_event},
};
use crate::{
    clock::ticks_to_us,
    error::{OsContext, WindowsError},
    win::handle::OwnedHandle,
};

const BUFFER_HNS: i64 = 1_000_000;
const POSITION_UNITS_PER_SECOND: i64 = 10_000_000;

#[derive(Debug, Default)]
pub struct WindowsAudioBackend {
    running: Option<Running>,
}

impl WindowsAudioBackend {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AudioBackend for WindowsAudioBackend {
    fn start(&mut self, sink: Box<dyn AudioSink>) -> Result<(), CallError> {
        self.stop();
        let running = Running::spawn("openremote-audio-capture", move |endpoints| {
            CaptureStream::open(endpoints, sink)
        })?;
        self.running = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        self.running = None;
    }
}

struct CaptureStream {
    endpoints: Endpoints,
    ready: OwnedHandle,
    sink: Box<dyn AudioSink>,
    loopback: Option<Loopback>,
    chunker: Chunker,
    scratch: Vec<f32>,
}

impl CaptureStream {
    fn open(endpoints: Endpoints, sink: Box<dyn AudioSink>) -> Result<Self, WindowsError> {
        let ready = auto_reset_event()?;
        let loopback = Loopback::open(&endpoints, &ready)?;
        Ok(Self {
            endpoints,
            ready,
            sink,
            loopback: Some(loopback),
            chunker: Chunker::default(),
            scratch: Vec::new(),
        })
    }
}

impl Stream for CaptureStream {
    fn ready(&self) -> HANDLE {
        self.ready.get()
    }

    fn service(&mut self) {
        let Some(loopback) = &self.loopback else {
            return;
        };
        if let Err(error) = loopback.drain(&mut self.chunker, &mut self.scratch, self.sink.as_ref()) {
            tracing::warn!(%error, "loopback capture stopped");
            self.loopback = None;
            self.chunker.reset();
        }
    }

    fn reopen(&mut self) {
        self.loopback = None;
        self.chunker.reset();
        match Loopback::open(&self.endpoints, &self.ready) {
            Ok(loopback) => self.loopback = Some(loopback),
            Err(error) => tracing::warn!(%error, "could not reopen loopback capture"),
        }
    }
}

impl fmt::Debug for CaptureStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaptureStream")
            .field("open", &self.loopback.is_some())
            .finish_non_exhaustive()
    }
}

struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Captured {
    frames: u32,
    at_us: Option<u64>,
    silent: bool,
}

impl Loopback {
    fn open(endpoints: &Endpoints, ready: &OwnedHandle) -> Result<Self, WindowsError> {
        let client = endpoints.open_default(AUDCLNT_STREAMFLAGS_LOOPBACK, BUFFER_HNS, ready)?;
        let capture = unsafe { client.GetService::<IAudioCaptureClient>() }.os("IAudioClient::GetService")?;
        unsafe { client.Start() }.os("IAudioClient::Start")?;
        Ok(Self { client, capture })
    }

    fn drain(
        &self,
        chunker: &mut Chunker,
        scratch: &mut Vec<f32>,
        sink: &dyn AudioSink,
    ) -> Result<(), WindowsError> {
        while self.next_packet_frames()? > 0 {
            let captured = self.take(scratch)?;
            let packet = if captured.silent {
                Packet::Silence(captured.frames as usize)
            } else {
                Packet::Audio(scratch)
            };
            chunker.push(captured.at_us, packet, |capture_us, samples| {
                sink.pcm(capture_us, samples);
            });
        }
        Ok(())
    }

    fn next_packet_frames(&self) -> Result<u32, WindowsError> {
        unsafe { self.capture.GetNextPacketSize() }.os("IAudioCaptureClient::GetNextPacketSize")
    }

    fn take(&self, scratch: &mut Vec<f32>) -> Result<Captured, WindowsError> {
        let mut data = std::ptr::null_mut();
        let mut frames = 0_u32;
        let mut flags = 0_u32;
        let mut position = 0_u64;
        unsafe {
            self.capture.GetBuffer(
                &raw mut data,
                &raw mut frames,
                &raw mut flags,
                None,
                Some(&raw mut position),
            )
        }
        .os("IAudioCaptureClient::GetBuffer")?;
        let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned() != 0;
        if !silent && !data.is_null() {
            let len = frames as usize * usize::from(FRAME_BYTES);
            decode_into(unsafe { std::slice::from_raw_parts(data, len) }, scratch);
        }
        unsafe { self.capture.ReleaseBuffer(frames) }.os("IAudioCaptureClient::ReleaseBuffer")?;
        let timed = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0.cast_unsigned() == 0;
        let at_us = i64::try_from(position)
            .ok()
            .filter(|_| timed)
            .map(|position| ticks_to_us(position, POSITION_UNITS_PER_SECOND));
        Ok(Captured {
            frames,
            at_us,
            silent: silent || data.is_null(),
        })
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        unsafe { self.client.Stop() }.ok();
    }
}
