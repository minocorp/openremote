#![forbid(unsafe_code)]

mod clock;
mod fake;
mod harness;
mod record;
mod sim;

pub use clock::{FakeClock, tokio_clock};
pub use fake::{
    AudioCall, ClipboardCall, DisplayCall, DisplayOp, FakeAudio, FakeClipboard, FakeDisplays, FakeInput,
    FakePresenter, FakePresenterFactory, FakeStream, FakeSystem, FrameStamp, InputCall, PresenterCall,
    StreamCall, SystemCall,
};
pub use harness::Harness;
pub use record::{EventLog, Recorder, replay};
pub use sim::{LinkStats, MAX_UDP_PAYLOAD, PathProfile, RateLimit, SimNet, SimPair, SimSocket};
