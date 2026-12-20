#[cfg(any(windows, test))]
mod color;
#[cfg(windows)]
mod commands;
#[cfg(any(windows, test))]
mod constants;
#[cfg(windows)]
mod factory;
#[cfg(windows)]
mod heaps;
#[cfg(any(windows, test))]
mod layout;
#[cfg(windows)]
mod overlay;
#[cfg(windows)]
mod panel;
#[cfg(windows)]
mod pipeline;
#[cfg(any(windows, test))]
mod pixels;
#[cfg(windows)]
mod presenter;
#[cfg(any(windows, test))]
mod refined;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod resources;
#[cfg(windows)]
mod screen;
#[cfg(windows)]
mod signals;
#[cfg(any(windows, test))]
mod stats;
#[cfg(windows)]
mod swap_chain;
#[cfg(any(windows, test))]
mod views;

#[cfg(windows)]
pub use factory::D3d12PresenterFactory;
