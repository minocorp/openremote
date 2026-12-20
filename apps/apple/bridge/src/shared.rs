use std::env;
use std::sync::Arc;

use openremote_app::SystemNetwork;
use openremote_media::Clock;
use openremote_platform_apple::{ApplePaths, KeychainSecretStore, keychain_access_group, monotonic_us};

const KEYCHAIN_GROUP: &str = "ai.minocorp.openremote";

#[derive(Debug)]
pub(crate) struct Shared {
    pub(crate) paths: Arc<ApplePaths>,
    pub(crate) secrets: Arc<KeychainSecretStore>,
    pub(crate) network: Arc<SystemNetwork>,
    pub(crate) clock: Clock,
}

impl Shared {
    pub(crate) fn for_current_user() -> Self {
        Self {
            paths: Arc::new(
                ApplePaths::for_current_user().unwrap_or_else(|_| ApplePaths::new(&env::temp_dir())),
            ),
            secrets: Arc::new(KeychainSecretStore::new(
                keychain_access_group().unwrap_or_else(|| KEYCHAIN_GROUP.to_owned()),
            )),
            network: Arc::new(SystemNetwork),
            clock: Clock::new(monotonic_us),
        }
    }
}
