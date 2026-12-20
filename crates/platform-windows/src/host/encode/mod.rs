#[cfg(any(windows, test))]
pub(crate) mod amf;
#[cfg(any(windows, test))]
pub(crate) mod d3d12;
#[cfg(windows)]
mod encoder;
pub(crate) mod engine;
pub(crate) mod ltr;

#[cfg(windows)]
pub(crate) use encoder::{CapturedFrame, EncodeLimits, EncoderConfig, VideoEncoder, limits, open};
