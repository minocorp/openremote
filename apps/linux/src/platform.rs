use std::sync::Arc;

use gtk::{gdk, prelude::*};
use openremote_app::{Device, IpcHost, Language, Platform, SystemNetwork, WallClock};
use openremote_media::{ClipboardBackend, CodecCaps};
use openremote_platform_linux::{
    FileSecretStore, GtkClipboard, GtkPresenterFactory, LinuxError, LinuxPaths, PipeWireAudioOutputFactory,
    TailscaledSocket, UnixSocketTransport, decode_caps,
};
use openremote_proto::wire;

const FALLBACK_REFRESH_MILLIHZ: u32 = 60_000;

pub(crate) fn live(language: Language) -> Result<(Platform, Arc<GtkPresenterFactory>), LinuxError> {
    let presenters = Arc::new(GtkPresenterFactory::new()?);
    let paths = LinuxPaths::user()?;
    let secrets = Arc::new(FileSecretStore::new(paths.secrets_dir()));
    let platform = Platform {
        device: Device {
            name: gtk::glib::host_name().to_string(),
            os: wire::Os::Linux,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            decode_caps: CodecCaps {
                decode: decode_caps(),
                ..CodecCaps::default()
            },
            screen: screen(),
        },
        language,
        presenters: presenters.clone(),
        audio: Some(Arc::new(PipeWireAudioOutputFactory::new())),
        clipboard: Some(Arc::new(|| -> Box<dyn ClipboardBackend> {
            Box::new(GtkClipboard::new())
        })),
        local_api: Some(Arc::new(TailscaledSocket::new())),
        network: Arc::new(SystemNetwork),
        clock: openremote_media::Clock::new(openremote_platform_linux::monotonic_us),
        wall_clock: WallClock::system(),
        paths: Arc::new(paths),
        secrets,
        biometric: None,
        host: Some(Box::new(IpcHost::new(UnixSocketTransport::for_app()?))),
        survey: None,
    };
    Ok((platform, presenters))
}

fn screen() -> wire::Screen {
    let monitor = gdk::Display::default()
        .and_then(|display| display.monitors().item(0))
        .and_downcast::<gdk::Monitor>();
    let Some(monitor) = monitor else {
        return wire::Screen::default();
    };
    let geometry = monitor.geometry();
    wire::Screen {
        logical_size: Some(wire::Size {
            width: u32::try_from(geometry.width()).unwrap_or_default(),
            height: u32::try_from(geometry.height()).unwrap_or_default(),
        }),
        scale_milli: milli(monitor.scale()),
        refresh_millihz: u32::try_from(monitor.refresh_rate())
            .ok()
            .filter(|refresh| *refresh > 0)
            .unwrap_or(FALLBACK_REFRESH_MILLIHZ),
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn milli(scale: f64) -> u32 {
    (scale * 1000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_scales_become_thousandths() {
        assert_eq!(milli(1.0), 1000);
        assert_eq!(milli(1.25), 1250);
        assert_eq!(milli(-1.0), 0);
    }
}
