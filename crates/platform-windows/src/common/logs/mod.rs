mod file;
mod rotation;

use std::path::PathBuf;

use openremote_store::Paths;

pub use self::file::{LogLimits, RotatingLog};

const LOGS: &str = "logs";

pub fn service_log_dir(paths: &impl Paths) -> PathBuf {
    paths.host_data().join(LOGS)
}

pub fn app_log_dir(paths: &impl Paths) -> PathBuf {
    paths.app_data().join(LOGS)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::common::WindowsPaths;

    #[test]
    fn the_service_logs_beside_host_data_and_the_app_beside_its_own_data() {
        let local = Path::new("local");
        let program = Path::new("program");
        let paths = WindowsPaths::new(local, program);

        assert_eq!(service_log_dir(&paths), program.join("OpenRemote").join("logs"));
        assert_eq!(app_log_dir(&paths), local.join("OpenRemote").join("logs"));
    }
}
