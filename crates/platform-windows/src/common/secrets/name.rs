use std::path::{Path, PathBuf};

const MAX_LEN: usize = 64;
const EXTENSION: &str = "dpapi";
const STAGING_EXTENSION: &str = "dpapi.tmp";
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
const NUMBERED_DEVICES: [&str; 2] = ["com", "lpt"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NameError {
    #[error("the secret name is empty")]
    Empty,
    #[error("the secret name is longer than {MAX_LEN} characters")]
    TooLong,
    #[error("secret names use only lowercase letters, digits, '-', '_' and '.'")]
    Character,
    #[error("a secret name cannot start or end with '.' or contain '..'")]
    Dots,
    #[error("the secret name is a reserved Windows device name")]
    Reserved,
}

pub(crate) fn secret_file(dir: &Path, name: &str) -> Result<PathBuf, NameError> {
    check(name)?;
    Ok(dir.join(format!("{name}.{EXTENSION}")))
}

pub(crate) fn staging_file(file: &Path) -> PathBuf {
    file.with_extension(STAGING_EXTENSION)
}

fn check(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.len() > MAX_LEN {
        return Err(NameError::TooLong);
    }
    if !name.bytes().all(allowed) {
        return Err(NameError::Character);
    }
    if name.starts_with('.') || name.ends_with('.') || name.contains("..") {
        return Err(NameError::Dots);
    }
    if is_device(name.split('.').next().unwrap_or(name)) {
        return Err(NameError::Reserved);
    }
    Ok(())
}

fn allowed(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_' | b'.')
}

fn is_device(stem: &str) -> bool {
    DEVICES.contains(&stem)
        || NUMBERED_DEVICES.iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .is_some_and(|rest| rest.len() == 1 && rest.bytes().all(|byte| byte.is_ascii_digit()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names_become_files_with_the_dpapi_extension_inside_the_folder() {
        let dir = Path::new("secrets");
        let longest = "k".repeat(MAX_LEN);
        let cases = [
            ("device-tls", "device-tls.dpapi".to_owned()),
            ("host_tls.v2", "host_tls.v2.dpapi".to_owned()),
            ("console", "console.dpapi".to_owned()),
            ("com10", "com10.dpapi".to_owned()),
            (longest.as_str(), format!("{longest}.dpapi")),
        ];
        for (name, file) in cases {
            assert_eq!(secret_file(dir, name), Ok(dir.join(file)), "{name}");
        }
    }

    #[test]
    fn names_that_could_escape_the_folder_or_alias_another_file_are_rejected() {
        let too_long = "k".repeat(MAX_LEN + 1);
        let cases = [
            ("", NameError::Empty),
            (too_long.as_str(), NameError::TooLong),
            ("../host-tls", NameError::Character),
            (r"..\host-tls", NameError::Character),
            ("nested/key", NameError::Character),
            ("C:key", NameError::Character),
            ("Device-TLS", NameError::Character),
            ("device tls", NameError::Character),
            ("key:stream", NameError::Character),
            ("kéy", NameError::Character),
            ("key\0", NameError::Character),
            ("..", NameError::Dots),
            (".hidden", NameError::Dots),
            ("trailing.", NameError::Dots),
            ("a..b", NameError::Dots),
            ("con", NameError::Reserved),
            ("nul.key", NameError::Reserved),
            ("com1", NameError::Reserved),
            ("lpt9.backup", NameError::Reserved),
            ("aux", NameError::Reserved),
        ];
        for (name, error) in cases {
            assert_eq!(secret_file(Path::new("secrets"), name), Err(error), "{name:?}");
        }
    }

    #[test]
    fn the_staging_file_sits_beside_the_secret_it_replaces() {
        let file = Path::new("secrets").join("host-tls.dpapi");

        assert_eq!(
            staging_file(&file),
            Path::new("secrets").join("host-tls.dpapi.tmp")
        );
    }
}
