use std::sync::Arc;

use openremote_media::{ColorSpace, DisplayInfo};

use super::portal::{Portal, PortalSession, PortalStream};
use crate::{
    capture::{Capture, CaptureEvents, CaptureSource, Screen},
    error::LinuxError,
    pipewire,
    wlroots::WaylandOutputs,
};

pub(crate) struct PortalCapture {
    portal: Arc<Portal>,
    outputs: Arc<WaylandOutputs>,
}

struct PortalStreamCapture {
    capture: Box<dyn Capture>,
    _session: Arc<PortalSession>,
}

impl PortalCapture {
    pub(crate) const fn new(portal: Arc<Portal>, outputs: Arc<WaylandOutputs>) -> Self {
        Self { portal, outputs }
    }
}

impl CaptureSource for PortalCapture {
    fn screen(&self, display: u32) -> Option<Screen> {
        self.outputs
            .current()
            .into_iter()
            .find(|output| output.id == display)
            .map(|output| Screen {
                size: output.pixel_size,
                color: ColorSpace::Srgb,
            })
    }

    fn start(
        &mut self,
        display: u32,
        fps: u32,
        events: CaptureEvents,
    ) -> Result<Box<dyn Capture>, LinuxError> {
        let outputs = self.outputs.current();
        let output = outputs
            .iter()
            .find(|output| output.id == display)
            .ok_or(LinuxError::Unavailable("display"))?;
        let session = self.portal.open()?;
        let stream = stream_for(output, outputs.len(), session.streams())
            .ok_or(LinuxError::Unavailable("a shared stream for the display"))?;
        let capture = pipewire::start_video(session.pipewire_remote()?, stream.node_id, fps, events)?;
        Ok(Box::new(PortalStreamCapture {
            capture,
            _session: session,
        }))
    }
}

impl Capture for PortalStreamCapture {
    fn set_fps(&mut self, fps: u32) {
        self.capture.set_fps(fps);
    }
}

fn stream_for<'a>(
    output: &DisplayInfo,
    outputs: usize,
    streams: &'a [PortalStream],
) -> Option<&'a PortalStream> {
    let origin = (output.origin.x, output.origin.y);
    streams
        .iter()
        .find(|stream| stream.position == Some(origin))
        .or(match streams {
            [only] if outputs == 1 => Some(only),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use openremote_media::{Point, Size};

    use super::*;

    fn output(x: i32, y: i32) -> DisplayInfo {
        DisplayInfo {
            id: 1,
            name: "DP-1".to_owned(),
            pixel_size: Size::new(2560, 1440),
            logical_size: Size::new(2560, 1440),
            scale_milli: 1000,
            refresh_millihz: 60_000,
            origin: Point { x, y },
            is_primary: false,
            is_virtual: false,
        }
    }

    fn stream(node_id: u32, position: Option<(i32, i32)>) -> PortalStream {
        PortalStream {
            node_id,
            position,
            size: Some((2560, 1440)),
            mapping_id: None,
        }
    }

    #[test]
    fn a_display_is_captured_from_the_stream_at_its_position() {
        let streams = [stream(40, Some((0, 0))), stream(41, Some((2560, 0)))];
        assert_eq!(
            stream_for(&output(2560, 0), 2, &streams).map(|s| s.node_id),
            Some(41)
        );
    }

    #[test]
    fn a_single_display_uses_the_single_stream_even_without_a_position() {
        let streams = [stream(40, None)];
        assert_eq!(
            stream_for(&output(0, 0), 1, &streams).map(|s| s.node_id),
            Some(40)
        );
    }

    #[test]
    fn an_unshared_display_has_no_stream() {
        let streams = [stream(40, Some((0, 0)))];
        assert_eq!(stream_for(&output(2560, 0), 2, &streams), None);
    }
}
