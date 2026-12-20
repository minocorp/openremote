#[cfg(windows)]
mod arguments;
#[cfg(windows)]
mod caps;
#[cfg(windows)]
mod d3d12;
#[cfg(windows)]
mod decoder;
#[cfg(any(windows, test))]
mod dxva;
#[cfg(any(windows, test))]
mod h264;
#[cfg(any(windows, test))]
mod hevc;
#[cfg(any(windows, test))]
mod job;
#[cfg(any(windows, test))]
mod profile;
#[cfg(windows)]
mod session;
#[cfg(any(windows, test))]
mod slots;
#[cfg(any(windows, test))]
mod stream;

#[cfg(windows)]
pub(crate) use caps::decode_caps;
#[cfg(windows)]
pub(crate) use decoder::{DecodedPicture, VideoDecoder};
