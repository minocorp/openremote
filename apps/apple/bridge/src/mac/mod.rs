mod setup;

use std::sync::Arc;

use openremote_app::{Device, HostConnector, InProcessHost, Platform, Surroundings};
use openremote_host::HostPlatform;
use openremote_media::ClipboardBackend;
use openremote_platform_apple::{
    AppleError, EventInputBackend, HostIndicator, MacDisplays, MacSystem, PasteboardClipboard,
    ScreenAudioBackend, ScreenStreamBackend, TailscaleConnector, downloads_folder, os_version, permissions,
    tailscale_app_url,
};
use openremote_proto::ipc::Backend;
use openremote_tailnet::LocalApiConnector;

use crate::shared::Shared;
use crate::{logging, viewer};

use self::setup::MacSetup;

pub(crate) fn mac_platform() -> Platform {
    logging::install();
    let shared = Shared::for_current_user();
    let local_api = crate::lab::daemon().unwrap_or_else(|| Arc::new(TailscaleConnector::new()));
    let viewer = viewer::platform(&shared);
    let host = match host_platform(&shared, &viewer.device, &local_api) {
        Ok(host) => Some(Box::new(InProcessHost::new(host)) as Box<dyn HostConnector>),
        Err(error) => {
            tracing::error!(%error, "hosting is unavailable");
            None
        }
    };
    Platform {
        clipboard: Some(Arc::new(pasteboard)),
        local_api: Some(local_api),
        host,
        survey: Some(Arc::new(surroundings)),
        ..viewer
    }
}

fn surroundings() -> Surroundings {
    Surroundings {
        os_version: os_version(),
        controls_some_apps_only: permissions::controls_some_apps_only(),
        tailscale_app_url: tailscale_app_url(),
    }
}

fn host_platform(
    shared: &Shared,
    device: &Device,
    local_api: &Arc<dyn LocalApiConnector>,
) -> Result<HostPlatform, AppleError> {
    Ok(HostPlatform {
        stream: Box::new(ScreenStreamBackend::new(&shared.paths.codec_caps_file())),
        input: Box::new(EventInputBackend::new()?),
        displays: Box::new(MacDisplays::new()),
        audio: Box::new(ScreenAudioBackend::default()),
        clipboard: Box::new(PasteboardClipboard::new()),
        system: Box::new(MacSystem::new(HostIndicator::new())),
        setup: Box::new(MacSetup),
        local_api: local_api.clone(),
        network: shared.network.clone(),
        clock: shared.clock.clone(),
        paths: shared.paths.clone(),
        secrets: shared.secrets.clone(),
        downloads: downloads_folder(),
        device_name: device.name.clone(),
        device_os: device.os,
        backend: Backend::Macos,
        unsupported: None,
        app_version: device.app_version.clone(),
    })
}

fn pasteboard() -> Box<dyn ClipboardBackend> {
    Box::new(PasteboardClipboard::new())
}
