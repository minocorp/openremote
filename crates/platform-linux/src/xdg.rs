use std::path::{Path, PathBuf};

use openremote_store::Paths;

use crate::error::LinuxError;

pub(crate) const APP_DIR: &str = "openremote";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct XdgDirs {
    pub(crate) config: PathBuf,
    pub(crate) cache: PathBuf,
    pub(crate) runtime: Option<PathBuf>,
}

impl XdgDirs {
    pub(crate) fn from_env(var: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let home = absolute(var("HOME"));
        let base = |name: &str, fallback: &str| {
            absolute(var(name)).or_else(|| home.as_ref().map(|home| home.join(fallback)))
        };
        Some(Self {
            config: base("XDG_CONFIG_HOME", ".config")?.join(APP_DIR),
            cache: base("XDG_CACHE_HOME", ".cache")?.join(APP_DIR),
            runtime: absolute(var("XDG_RUNTIME_DIR")).map(|dir| dir.join(APP_DIR)),
        })
    }
}

fn absolute(value: Option<String>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

const SECRETS_DIR: &str = "secrets";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxPaths {
    app_data: PathBuf,
    cache: PathBuf,
    host_data: PathBuf,
}

impl LinuxPaths {
    pub fn user() -> Result<Self, LinuxError> {
        XdgDirs::from_env(|name| std::env::var(name).ok())
            .map(|dirs| Self::from_xdg(&dirs))
            .ok_or(LinuxError::Unavailable("HOME"))
    }

    pub fn system() -> Self {
        Self {
            app_data: system_data_dir().to_owned(),
            cache: system_cache_dir().to_owned(),
            host_data: system_data_dir().to_owned(),
        }
    }

    pub fn secrets_dir(&self) -> PathBuf {
        self.host_data.join(SECRETS_DIR)
    }

    fn from_xdg(dirs: &XdgDirs) -> Self {
        Self {
            app_data: dirs.config.clone(),
            cache: dirs.cache.clone(),
            host_data: dirs.config.clone(),
        }
    }
}

impl Paths for LinuxPaths {
    fn app_data(&self) -> &Path {
        &self.app_data
    }

    fn cache(&self) -> &Path {
        &self.cache
    }

    fn host_data(&self) -> &Path {
        &self.host_data
    }

    #[cfg(target_os = "linux")]
    fn free_bytes(&self, folder: &Path) -> Option<u64> {
        let stat = rustix::fs::statvfs(folder).ok()?;
        stat.f_bavail.checked_mul(stat.f_frsize)
    }
}

pub(crate) fn system_data_dir() -> &'static Path {
    Path::new("/var/lib/openremote")
}

pub(crate) fn system_cache_dir() -> &'static Path {
    Path::new("/var/cache/openremote")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn dirs(vars: &[(&str, &str)]) -> Option<XdgDirs> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        XdgDirs::from_env(|name| vars.get(name).cloned())
    }

    #[test]
    fn xdg_variables_choose_the_directories() {
        assert_eq!(
            dirs(&[
                ("HOME", "/home/alice"),
                ("XDG_CONFIG_HOME", "/data/config"),
                ("XDG_CACHE_HOME", "/data/cache"),
                ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ]),
            Some(XdgDirs {
                config: PathBuf::from("/data/config/openremote"),
                cache: PathBuf::from("/data/cache/openremote"),
                runtime: Some(PathBuf::from("/run/user/1000/openremote")),
            })
        );
    }

    #[test]
    fn missing_or_relative_variables_fall_back_to_home() {
        assert_eq!(
            dirs(&[("HOME", "/home/alice"), ("XDG_CONFIG_HOME", "relative/config")]),
            Some(XdgDirs {
                config: PathBuf::from("/home/alice/.config/openremote"),
                cache: PathBuf::from("/home/alice/.cache/openremote"),
                runtime: None,
            })
        );
    }

    #[test]
    fn the_default_mode_keeps_host_data_with_the_app_data() {
        let dirs = dirs(&[("HOME", "/home/alice")]).unwrap();
        let paths = LinuxPaths::from_xdg(&dirs);
        assert_eq!(paths.app_data(), Path::new("/home/alice/.config/openremote"));
        assert_eq!(paths.host_data(), paths.app_data());
        assert_eq!(paths.cache(), Path::new("/home/alice/.cache/openremote"));
        assert_eq!(
            paths.secrets_dir(),
            PathBuf::from("/home/alice/.config/openremote/secrets")
        );
    }

    #[test]
    fn system_mode_keeps_everything_under_var() {
        let paths = LinuxPaths::system();
        assert_eq!(paths.host_data(), Path::new("/var/lib/openremote"));
        assert_eq!(paths.app_data(), Path::new("/var/lib/openremote"));
        assert_eq!(paths.cache(), Path::new("/var/cache/openremote"));
    }

    #[test]
    fn without_a_home_or_xdg_variables_there_is_nowhere_to_store() {
        assert_eq!(dirs(&[]), None);
        assert_eq!(dirs(&[("HOME", "relative")]), None);
    }

    #[test]
    fn system_mode_keeps_its_data_under_var_lib() {
        assert_eq!(system_data_dir(), Path::new("/var/lib/openremote"));
        assert_eq!(system_cache_dir(), Path::new("/var/cache/openremote"));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn an_existing_folder_has_known_free_space_and_a_missing_one_does_not() {
        let folder = tempfile::tempdir().unwrap();
        let paths = LinuxPaths::system();
        assert!(paths.free_bytes(folder.path()).is_some_and(|free| free > 0));
        assert_eq!(paths.free_bytes(&folder.path().join("missing")), None);
    }
}
