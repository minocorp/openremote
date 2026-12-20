use std::{sync::Arc, time::Duration};

use openremote_media::{Arrangement, CallError, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink};
use std::sync::mpsc::RecvTimeoutError;

use super::{plan::DisplayFacts, view::View, worker::Worker};

const POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub(crate) struct KmsDisplays {
    view: Arc<View>,
    watcher: Option<Worker>,
}

impl KmsDisplays {
    pub(crate) fn new(view: Arc<View>) -> Self {
        Self { view, watcher: None }
    }
}

fn infos(view: &View) -> Vec<DisplayInfo> {
    view.displays().iter().map(DisplayFacts::info).collect()
}

pub(crate) fn change(known: &mut Vec<DisplayInfo>, current: Vec<DisplayInfo>) -> Option<Vec<DisplayInfo>> {
    if *known == current {
        return None;
    }
    known.clone_from(&current);
    Some(current)
}

impl DisplayBackend for KmsDisplays {
    fn displays(&self) -> Vec<DisplayInfo> {
        infos(&self.view)
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        let view = Arc::clone(&self.view);
        let mut known = infos(&view);
        self.watcher = Worker::spawn("openremote-displays", move |inbox| {
            while let Err(RecvTimeoutError::Timeout) = inbox.recv_timeout(POLL_INTERVAL) {
                if let Some(displays) = change(&mut known, infos(&view)) {
                    sink.changed(displays);
                }
            }
        })
        .inspect_err(|error| tracing::warn!(%error, "watching the displays failed to start"))
        .ok();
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

#[cfg(test)]
mod tests {
    use openremote_media::{Point, Size};

    use super::*;

    fn info(name: &str, w: u32) -> DisplayInfo {
        DisplayInfo {
            id: 1,
            name: name.to_owned(),
            pixel_size: Size::new(w, 600),
            logical_size: Size::new(w, 600),
            scale_milli: 1000,
            refresh_millihz: 60_000,
            origin: Point::default(),
            is_primary: true,
            is_virtual: false,
        }
    }

    #[test]
    fn only_a_changed_display_list_is_reported_and_remembered() {
        let mut known = vec![info("HDMI-A-1", 800)];
        assert_eq!(change(&mut known, vec![info("HDMI-A-1", 800)]), None);
        let replugged = vec![info("HDMI-A-1", 1024)];
        assert_eq!(change(&mut known, replugged.clone()), Some(replugged.clone()));
        assert_eq!(known, replugged);
        assert_eq!(change(&mut known, replugged), None);
    }

    #[test]
    fn unplugging_every_display_is_a_change() {
        let mut known = vec![info("HDMI-A-1", 800)];
        assert_eq!(change(&mut known, Vec::new()), Some(Vec::new()));
    }
}
