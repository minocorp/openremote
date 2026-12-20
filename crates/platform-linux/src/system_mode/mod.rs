mod cmdline;
mod displays;
mod input;
mod kms;
mod machine;
mod map;
mod plan;
mod source;
mod system;
mod text;
mod uinput;
mod view;
mod worker;

use std::path::Path;

use openremote_proto::ipc::Backend;

use crate::{
    absent::{NoAudio, NoClipboard},
    encode::encode_caps,
    host::{HostBackends, NoSetup},
    stream::CaptureStreamBackend,
};
use displays::KmsDisplays;
use source::KmsSource;
use system::{SystemFacts, SystemMode};
use uinput::UinputInput;
use view::View;

const KERNEL_COMMAND_LINE: &str = "/proc/cmdline";

pub fn open_system_host(cache_dir: &Path) -> HostBackends {
    let command_line = std::fs::read_to_string(KERNEL_COMMAND_LINE).unwrap_or_default();
    let (view, device) = View::open(cmdline::virtual_connectors(&command_line));
    let layout_view = std::sync::Arc::clone(&view);
    let input = UinputInput::open(move || layout_view.displays());
    let facts = SystemFacts {
        screen_granted: device.screen_granted(),
        input_granted: input.granted(),
    };
    HostBackends {
        stream: Box::new(CaptureStreamBackend::new(
            Box::new(KmsSource::new(std::sync::Arc::clone(&view))),
            encode_caps(cache_dir),
        )),
        input: Box::new(input),
        displays: Box::new(KmsDisplays::new(view)),
        audio: Box::new(NoAudio),
        clipboard: Box::new(NoClipboard),
        system: Box::new(SystemMode::new(facts)),
        setup: Box::new(NoSetup),
        backend: Backend::LinuxSystem,
        unsupported: device.unsupported(),
    }
}
