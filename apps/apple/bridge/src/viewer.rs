use std::sync::Arc;

use openremote_app::{Device, Language, Platform, WallClock, preferred_language, text};
use openremote_media::PresenterFactory;
use openremote_platform_apple::{
    AppleError, EngineAudioOutputFactory, MetalPresenterFactory, SecureEnclaveKey, app_version, codec_caps,
    device_name, device_os, main_screen, preferred_languages,
};

use crate::shared::Shared;
use crate::unavailable::NoPresenter;

const FALLBACK_NAME: &str = "Apple device";
const BIOMETRIC_REASON: &str = "phase.authenticating.title";

pub(crate) fn platform(shared: &Shared) -> Platform {
    let language = language();
    Platform {
        device: device(shared),
        language,
        presenters: presenters(),
        audio: Some(Arc::new(EngineAudioOutputFactory)),
        clipboard: None,
        local_api: None,
        network: shared.network.clone(),
        clock: shared.clock.clone(),
        wall_clock: WallClock::system(),
        paths: shared.paths.clone(),
        secrets: shared.secrets.clone(),
        biometric: match enclave_key(language) {
            Ok(key) => Some(Arc::new(key)),
            Err(error) => {
                tracing::info!(%error, "biometric sign-in is unavailable");
                None
            }
        },
        host: None,
        survey: None,
    }
}

fn device(shared: &Shared) -> Device {
    Device {
        name: device_name().unwrap_or_else(|| FALLBACK_NAME.to_owned()),
        os: device_os(),
        app_version: app_version().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned()),
        decode_caps: codec_caps(&shared.paths.codec_caps_file()),
        screen: main_screen(),
    }
}

fn language() -> Language {
    let languages = preferred_languages();
    preferred_language(languages.iter().map(String::as_str))
}

fn presenters() -> Arc<dyn PresenterFactory> {
    match MetalPresenterFactory::new() {
        Ok(factory) => Arc::new(factory),
        Err(error) => {
            tracing::error!(%error, "Metal is unavailable");
            Arc::new(NoPresenter)
        }
    }
}

fn enclave_key(language: Language) -> Result<SecureEnclaveKey, AppleError> {
    let reason = text(language, BIOMETRIC_REASON).unwrap_or_default();
    SecureEnclaveKey::load(reason)?.map_or_else(|| SecureEnclaveKey::create(reason), Ok)
}
