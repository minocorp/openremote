use std::env;
use std::sync::Arc;

use futures::executor::block_on;
use openremote_app::{Device, IpcHost, Platform, SystemNetwork, WallClock, preferred_language};
use openremote_media::{Clock, PresenterFactory};
use openremote_platform_windows::{
    AppPipe, D3d12PresenterFactory, DpapiSecretStore, HelloKey, PrimaryScreen, TailscalePipe,
    WasapiOutputFactory, WindowsPaths, app_log_dir, app_secret_dir, device_name, monotonic_us,
    preferred_languages, primary_screen,
};
use openremote_proto::wire;

use crate::clipboard::WindowsClipboards;
use crate::logging;
use crate::unavailable::NoPresenter;

const FALLBACK_NAME: &str = "Windows";
const HELLO_KEY: &str = "ai.minocorp.openremote";

pub(crate) fn windows_platform() -> Platform {
    let paths = WindowsPaths::from_env().unwrap_or_else(|_| temporary_paths());
    logging::init(&app_log_dir(&paths));
    let presenter = D3d12PresenterFactory::new().ok();
    let languages = preferred_languages().unwrap_or_default();
    Platform {
        device: Device {
            name: device_name().unwrap_or_else(|_| FALLBACK_NAME.to_owned()),
            os: wire::Os::Windows,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            decode_caps: presenter.as_ref().map_or_default(D3d12PresenterFactory::caps),
            screen: primary_screen().map_or_default(screen),
        },
        language: preferred_language(languages.iter().map(String::as_str)),
        presenters: presenters(presenter),
        audio: Some(Arc::new(WasapiOutputFactory::new())),
        clipboard: Some(Arc::new(WindowsClipboards)),
        local_api: Some(Arc::new(TailscalePipe)),
        network: Arc::new(SystemNetwork),
        clock: Clock::new(monotonic_us),
        wall_clock: WallClock::system(),
        secrets: Arc::new(DpapiSecretStore::new(app_secret_dir(&paths))),
        paths: Arc::new(paths),
        biometric: match block_on(HelloKey::open_or_create(HELLO_KEY)) {
            Ok(key) => Some(Arc::new(key)),
            Err(_) => None,
        },
        host: Some(Box::new(IpcHost::new(AppPipe))),
        survey: None,
    }
}

fn presenters(presenter: Option<D3d12PresenterFactory>) -> Arc<dyn PresenterFactory> {
    match presenter {
        Some(presenter) => Arc::new(presenter),
        None => Arc::new(NoPresenter),
    }
}

fn screen(primary: PrimaryScreen) -> wire::Screen {
    wire::Screen {
        logical_size: Some(primary.logical_size.into()),
        scale_milli: primary.scale_milli,
        refresh_millihz: primary.refresh_millihz,
    }
}

fn temporary_paths() -> WindowsPaths {
    let temporary = env::temp_dir();
    WindowsPaths::new(&temporary, &temporary)
}
