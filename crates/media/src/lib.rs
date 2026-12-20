#![forbid(unsafe_code)]

#[cfg(feature = "remote")]
extern crate self as openremote_media;

mod backend;
pub mod bitstream;
mod clock;
mod gate;
pub mod keymap;
mod negotiate;
mod present;
pub mod refine;
#[cfg(feature = "remote")]
pub mod remote;
pub mod schedule;
mod types;

pub use backend::{
    AudioBackend, AudioSink, ClipboardBackend, ClipboardProvider, ClipboardSink, DisplayBackend, DisplaySink,
    InputBackend, StreamBackend, StreamSink, SystemBackend, SystemSink,
};
#[cfg(feature = "remote")]
pub use backend::{
    audio_backend_remote, audio_sink_remote, clipboard_backend_remote, clipboard_provider_remote,
    clipboard_sink_remote, display_backend_remote, display_sink_remote, input_backend_remote,
    stream_backend_remote, stream_sink_remote, system_backend_remote, system_sink_remote,
};
pub use bytes::Bytes;
pub use clock::{Clock, HandBack, Handoff, HandoffDone};
pub use gate::{AfterFailure, KeyframeGate};
pub use negotiate::{Link, Negotiated, Target, negotiate};
pub use present::{
    AudioOutput, AudioOutputFactory, PresentStats, Presenter, PresenterFactory, PresenterSink, Surface,
};
pub use types::*;
