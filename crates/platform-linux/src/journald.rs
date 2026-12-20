use std::io;

pub fn journald_layer(identifier: &str) -> io::Result<tracing_journald::Layer> {
    Ok(tracing_journald::layer()?.with_syslog_identifier(identifier.to_owned()))
}
