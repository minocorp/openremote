use std::path::Path;

use openremote_platform_windows::{LogLimits, RotatingLog};
use tracing_subscriber::filter::LevelFilter;

const LOG_STEM: &str = "app";

pub(crate) fn init(dir: &Path) {
    if let Ok(log) = RotatingLog::open(dir, LOG_STEM, LogLimits::default()) {
        let _ = tracing_subscriber::fmt()
            .with_writer(log)
            .with_ansi(false)
            .with_max_level(LevelFilter::INFO)
            .try_init();
    }
}
