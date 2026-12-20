mod clips;
mod color;
mod decode;
mod gpu;
mod gtk;
mod layout;
mod modifiers;
mod output;
mod overlay;
mod planes;
mod presenter;
mod render;
mod slots;
mod stats;

pub use decode::decode_caps;
pub use gtk::GtkPresenterFactory;

#[cfg(test)]
mod presenter_tests;
#[cfg(test)]
mod render_tests;
