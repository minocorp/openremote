use openremote_platform_linux::journald_layer;
use tracing_subscriber::{filter::LevelFilter, layer::SubscriberExt, util::SubscriberInitExt};

const IDENTIFIER: &str = "openremote-hostd";

pub(super) fn init() {
    let journald = journald_layer(IDENTIFIER).ok();
    let console = journald
        .is_none()
        .then(|| tracing_subscriber::fmt::layer().with_writer(std::io::stderr));
    tracing_subscriber::registry()
        .with(journald)
        .with(console)
        .with(LevelFilter::INFO)
        .init();
}
