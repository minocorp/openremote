use std::path::{Path, PathBuf};

const USER_DIRS: &str = "user-dirs.dirs";
const DOWNLOAD_KEY: &str = "XDG_DOWNLOAD_DIR=";
const DEFAULT_DOWNLOADS: &str = "Downloads";

pub(super) fn from_environment(variable: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let home = variable("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())?;
    let config = variable("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|config| config.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let user_dirs = std::fs::read_to_string(config.join(USER_DIRS)).ok();
    Some(download_dir(user_dirs.as_deref(), &home))
}

fn download_dir(user_dirs: Option<&str>, home: &Path) -> PathBuf {
    user_dirs
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix(DOWNLOAD_KEY))
        })
        .and_then(|value| expand(value, home))
        .unwrap_or_else(|| home.join(DEFAULT_DOWNLOADS))
}

fn expand(value: &str, home: &Path) -> Option<PathBuf> {
    let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
    match value.strip_prefix("$HOME") {
        Some(rest) => {
            let rest = rest.trim_start_matches('/');
            Some(if rest.is_empty() {
                home.to_owned()
            } else {
                home.join(rest)
            })
        }
        None => Some(PathBuf::from(value)).filter(|path| path.is_absolute()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/alice";

    #[test]
    fn the_xdg_user_dirs_file_names_the_download_folder() {
        let cases = [
            (None, "/home/alice/Downloads"),
            (
                Some("XDG_DESKTOP_DIR=\"$HOME/Desktop\"\n"),
                "/home/alice/Downloads",
            ),
            (
                Some("XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\n"),
                "/home/alice/Downloads",
            ),
            (
                Some("# written by xdg-user-dirs\nXDG_DOWNLOAD_DIR=\"$HOME/다운로드\"\n"),
                "/home/alice/다운로드",
            ),
            (Some("XDG_DOWNLOAD_DIR=\"/data/incoming\"\n"), "/data/incoming"),
            (Some("XDG_DOWNLOAD_DIR=\"$HOME/\"\n"), "/home/alice"),
            (
                Some("XDG_DOWNLOAD_DIR=\"relative/path\"\n"),
                "/home/alice/Downloads",
            ),
            (Some("XDG_DOWNLOAD_DIR=$HOME/Unquoted\n"), "/home/alice/Downloads"),
        ];
        for (user_dirs, expected) in cases {
            assert_eq!(
                download_dir(user_dirs, Path::new(HOME)),
                Path::new(expected),
                "{user_dirs:?}"
            );
        }
    }

    #[test]
    fn without_a_home_directory_there_is_no_download_folder() {
        assert_eq!(from_environment(|_| None), None);
        assert_eq!(from_environment(|_| Some("relative".to_owned())), None);
    }

    #[test]
    fn the_user_dirs_file_is_read_from_the_xdg_config_home() {
        let config = tempfile::tempdir().unwrap();
        std::fs::write(
            config.path().join(USER_DIRS),
            "XDG_DOWNLOAD_DIR=\"$HOME/Incoming\"\n",
        )
        .unwrap();
        let config_home = config.path().to_str().unwrap().to_owned();
        let found = from_environment(|name| match name {
            "HOME" => Some(HOME.to_owned()),
            "XDG_CONFIG_HOME" => Some(config_home.clone()),
            _ => None,
        });
        assert_eq!(found, Some(PathBuf::from("/home/alice/Incoming")));
    }
}
