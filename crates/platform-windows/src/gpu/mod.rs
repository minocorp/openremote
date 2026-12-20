#[cfg(windows)]
mod adapter;
#[cfg(windows)]
mod device;
#[cfg(windows)]
mod fence;
#[cfg(windows)]
mod shader;
#[cfg(windows)]
mod shared;
pub(crate) mod vendor;

#[cfg(windows)]
pub(crate) use adapter::{Adapter, factory};
#[cfg(windows)]
pub(crate) use device::{Gpu, d3d12_device};
#[cfg(windows)]
pub(crate) use fence::wait_for_fence;
#[cfg(windows)]
pub(crate) use shader::compile_shader;
#[cfg(windows)]
pub(crate) use shared::{SharedFence, SharedTexture};
