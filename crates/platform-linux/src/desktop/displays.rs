use std::sync::Arc;

use openremote_media::{Arrangement, CallError, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink};

use crate::wlroots::WaylandOutputs;

pub(crate) struct PortalDisplays {
    outputs: Arc<WaylandOutputs>,
}

impl PortalDisplays {
    pub(crate) const fn new(outputs: Arc<WaylandOutputs>) -> Self {
        Self { outputs }
    }
}

impl DisplayBackend for PortalDisplays {
    fn displays(&self) -> Vec<DisplayInfo> {
        self.outputs.current()
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        self.outputs
            .watch(Box::new(move |displays| sink.changed(displays)));
    }

    fn set_mode(&mut self, _id: u32, _mode: DisplayMode) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn create_virtual(&mut self, _mode: DisplayMode) -> Result<u32, CallError> {
        Err(CallError::Unsupported)
    }

    fn resize_virtual(&mut self, _id: u32, _mode: DisplayMode) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn destroy_virtual(&mut self, _id: u32) {}

    fn snapshot(&self) -> Arrangement {
        Arrangement::default()
    }

    fn restore(&mut self, _arrangement: &Arrangement) -> Result<(), CallError> {
        Ok(())
    }
}
