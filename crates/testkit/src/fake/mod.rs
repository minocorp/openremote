mod audio;
mod clipboard;
mod display;
mod input;
mod present;
mod stamp;
mod stream;
mod system;
#[cfg(test)]
mod witness;

pub use audio::{AudioCall, FakeAudio};
pub use clipboard::{ClipboardCall, FakeClipboard};
pub use display::{DisplayCall, DisplayOp, FakeDisplays};
pub use input::{FakeInput, InputCall};
pub use present::{FakePresenter, FakePresenterFactory, PresenterCall};
pub use stamp::FrameStamp;
pub use stream::{FakeStream, StreamCall};
pub use system::{FakeSystem, SystemCall};
