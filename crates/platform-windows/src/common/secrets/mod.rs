#[cfg(windows)]
mod dpapi;
mod name;
#[cfg(windows)]
mod store;

use std::path::PathBuf;

use openremote_store::Paths;

#[cfg(windows)]
pub use self::store::{DpapiSecretStore, HostKeyStore};

const SECRETS: &str = "secrets";

pub fn app_secret_dir(paths: &impl Paths) -> PathBuf {
    paths.app_data().join(SECRETS)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::common::WindowsPaths;

    #[test]
    fn the_app_keeps_its_secrets_beside_its_own_data() {
        let paths = WindowsPaths::new(Path::new("local"), Path::new("program"));

        assert_eq!(
            app_secret_dir(&paths),
            Path::new("local").join("OpenRemote").join("secrets")
        );
    }
}
