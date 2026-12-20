mod chunker;
mod pcm;
mod queue;

#[cfg(windows)]
mod apartment;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod endpoints;
#[cfg(windows)]
mod listener;
#[cfg(windows)]
mod output;
#[cfg(windows)]
mod stream;

#[cfg(windows)]
pub use capture::WindowsAudioBackend;
#[cfg(windows)]
pub use output::WasapiOutputFactory;
