pub const LOG_SUBSYSTEM: &str = "ai.minocorp.openremote";

pub fn os_log_layer(category: &str) -> tracing_oslog::OsLogger {
    tracing_oslog::OsLogger::new(LOG_SUBSYSTEM, category)
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    #[test]
    fn events_flow_into_the_unified_log_without_failing() {
        let subscriber = tracing_subscriber::registry().with(os_log_layer("tests"));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(frames = 3, "unified log smoke test");
        });
    }
}
