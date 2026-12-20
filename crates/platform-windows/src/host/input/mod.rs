#[cfg(windows)]
mod backend;
#[cfg(windows)]
mod inject;
mod keys;
#[cfg(windows)]
mod monitors;
mod pointer;
mod pressed;
mod repeat;
#[cfg(windows)]
mod sas;
mod sas_policy;
#[cfg(windows)]
mod settings;
mod text;
mod wheel;

#[cfg(windows)]
pub use backend::WindowsInputBackend;
#[cfg(windows)]
pub use sas::send_secure_attention;
