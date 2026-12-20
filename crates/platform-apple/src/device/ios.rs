use objc2::MainThreadMarker;
use objc2_ui_kit::{UIDevice, UIScreen, UIUserInterfaceIdiom};
use openremote_proto::wire;

const MILLI: f64 = 1000.0;

pub fn device_name() -> Option<String> {
    MainThreadMarker::new()
        .map(|main| UIDevice::currentDevice(main).name().to_string())
        .filter(|name| !name.is_empty())
}

pub fn device_os() -> wire::Os {
    let pad = MainThreadMarker::new()
        .is_some_and(|main| UIDevice::currentDevice(main).userInterfaceIdiom() == UIUserInterfaceIdiom::Pad);
    if pad { wire::Os::Ipados } else { wire::Os::Ios }
}

#[expect(deprecated)]
pub fn main_screen() -> wire::Screen {
    MainThreadMarker::new().map_or_default(|main| screen(&UIScreen::mainScreen(main)))
}

fn screen(screen: &UIScreen) -> wire::Screen {
    let size = screen.bounds().size;
    wire::Screen {
        logical_size: Some(wire::Size {
            width: rounded(size.width),
            height: rounded(size.height),
        }),
        scale_milli: rounded(screen.scale() * MILLI),
        refresh_millihz: u32::try_from(screen.maximumFramesPerSecond())
            .unwrap_or(0)
            .saturating_mul(1000),
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn rounded(value: f64) -> u32 {
    value.round().clamp(0.0, f64::from(u32::MAX)) as u32
}
