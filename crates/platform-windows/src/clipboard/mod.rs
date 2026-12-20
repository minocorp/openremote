mod codec;
mod drop_files;
mod html;
mod image;
mod little_endian;
mod text;

#[cfg(windows)]
mod backend;
#[cfg(windows)]
mod ids;
#[cfg(windows)]
mod owner;
#[cfg(windows)]
mod session;

#[cfg(windows)]
pub use backend::WindowsClipboardBackend;
