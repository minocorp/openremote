use openremote_platform_apple::os_log_layer;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

const CATEGORY: &str = "core";

pub(crate) fn install() {
    let _ = tracing_subscriber::registry()
        .with(os_log_layer(CATEGORY))
        .with(LevelFilter::INFO)
        .try_init();
}
