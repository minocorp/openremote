use std::{fmt, path::Path};

use openremote_media::{
    CallError, CodecCaps, ColorSpace, Rect, Size, StreamBackend, StreamParams, StreamRequest, StreamSink,
};

use super::{control::Control, session::Session};
use crate::{
    error::WindowsError,
    host::{
        capture::DisplayOutput,
        encode::{CapturedFrame, EncoderConfig},
        probe::codec_caps,
        visibility::CaptureVisibility,
    },
};

const PREPARED_FPS: u32 = 60;
const PREPARED_BITRATE: u32 = 10_000_000;

pub struct WindowsStreamBackend {
    caps: CodecCaps,
    visibility: CaptureVisibility,
    session: Option<Session>,
}

impl WindowsStreamBackend {
    pub(crate) fn new(codec_cache: &Path, visibility: CaptureVisibility) -> Self {
        Self {
            caps: codec_caps(codec_cache),
            visibility,
            session: None,
        }
    }

    fn open(&mut self, display: u32, config: EncoderConfig) -> Result<&mut Session, WindowsError> {
        self.session = None;
        Ok(self
            .session
            .insert(Session::open(display, config, self.visibility.clone())?))
    }

    fn control(&self, change: impl FnOnce(&mut Control<CapturedFrame>)) {
        if let Some(session) = &self.session {
            session.control(change);
        }
    }
}

impl fmt::Debug for WindowsStreamBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WindowsStreamBackend")
            .field("caps", &self.caps)
            .field("display", &self.session.as_ref().map(|session| session.display))
            .finish_non_exhaustive()
    }
}

impl StreamBackend for WindowsStreamBackend {
    fn caps(&self) -> CodecCaps {
        self.caps.clone()
    }

    fn prepare(&mut self, display: u32) -> Result<(), CallError> {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.display == display)
        {
            return Ok(());
        }
        let native = DisplayOutput::find(display)?.size;
        let config = prepared_config(&self.caps, native).ok_or(CallError::Unsupported)?;
        self.open(display, config)?;
        Ok(())
    }

    fn start(
        &mut self,
        request: StreamRequest,
        sink: Box<dyn StreamSink>,
    ) -> Result<StreamParams, CallError> {
        let config = requested_config(&request);
        let reusable = self
            .session
            .as_ref()
            .is_some_and(|session| session.serves(request.display, &config));
        let session = match self.session.as_mut() {
            Some(session) if reusable => session,
            _ => self.open(request.display, config)?,
        };
        session.set_bitrate(request.bitrate);
        session.set_fps(request.fps);
        let format = session.start(request.epoch, sink)?;
        Ok(StreamParams {
            codec: config.codec,
            chroma: format.chroma,
            bit_depth: format.bit_depth,
            pixel_size: config.size,
            fps: request.fps,
            color: config.color,
            ltr: config.ltr,
        })
    }

    fn stop(&mut self) {
        self.session = None;
    }

    fn set_bitrate(&mut self, bps: u32) {
        if let Some(session) = &mut self.session {
            session.set_bitrate(bps);
        }
    }

    fn set_fps(&mut self, fps: u32) {
        if let Some(session) = &mut self.session {
            session.set_fps(fps);
        }
    }

    fn hold_encoding(&mut self, on: bool) {
        self.control(|control| control.hold(on));
    }

    fn request_keyframe(&mut self) {
        self.control(Control::request_keyframe);
    }

    fn reference_ltr(&mut self, frame: u32) {
        self.control(|control| control.recover_from(frame));
    }

    fn capture_tiles(&mut self, rects: &[Rect]) {
        self.control(|control| control.capture_tiles(rects));
    }
}

fn prepared_config(caps: &CodecCaps, native: Size) -> Option<EncoderConfig> {
    let cap = caps.encode.iter().find(|cap| native.fits_within(cap.max))?;
    Some(EncoderConfig {
        codec: cap.codec,
        chroma: cap.chroma,
        bit_depth: cap.bit_depth,
        size: native,
        fps: PREPARED_FPS.min(cap.max_fps),
        bitrate: PREPARED_BITRATE,
        ltr: cap.ltr,
        color: ColorSpace::Srgb,
    })
}

const fn requested_config(request: &StreamRequest) -> EncoderConfig {
    EncoderConfig {
        codec: request.codec,
        chroma: request.chroma,
        bit_depth: request.bit_depth,
        size: request.pixel_size,
        fps: request.fps,
        bitrate: request.bitrate,
        ltr: request.ltr,
        color: ColorSpace::Srgb,
    }
}
