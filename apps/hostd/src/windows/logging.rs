use std::path::Path;

use openremote_platform_windows::{LogLimits, RotatingLog};
use tracing::Level;

pub(super) fn init(dir: &Path, stem: &str) {
    if let Ok(log) = RotatingLog::open(dir, stem, LogLimits::default()) {
        tracing_subscriber::fmt()
            .with_writer(log)
            .with_ansi(false)
            .with_max_level(Level::INFO)
            .init();
    }
}
