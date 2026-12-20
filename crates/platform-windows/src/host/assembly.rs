use std::path::Path;

use openremote_media::IndicatorText;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

use crate::{
    agent::AgentBackends,
    clipboard::WindowsClipboardBackend,
    error::WindowsError,
    host::{
        audio::WindowsAudioBackend, display::WindowsDisplayBackend, input::WindowsInputBackend,
        stream::WindowsStreamBackend, system::WindowsSystemBackend, visibility::CaptureVisibility,
    },
};

pub fn agent_backends(codec_cache: &Path, indicator: IndicatorText) -> Result<AgentBackends, WindowsError> {
    if let Err(error) = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
        tracing::debug!(%error, "the process DPI awareness was already set");
    }
    let visibility = CaptureVisibility::default();
    Ok(AgentBackends {
        stream: Box::new(WindowsStreamBackend::new(codec_cache, visibility.clone())),
        input: Box::new(WindowsInputBackend::new()?),
        display: Box::new(WindowsDisplayBackend::new()?),
        audio: Box::new(WindowsAudioBackend::new()),
        clipboard: Box::new(WindowsClipboardBackend::new()?),
        system: Box::new(WindowsSystemBackend::new(visibility, indicator)?),
    })
}
