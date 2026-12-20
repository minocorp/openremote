use std::ffi::OsString;
use std::path::{Path, PathBuf};

use openremote_store::Paths;

use crate::WindowsError;

const PRODUCT: &str = "OpenRemote";
const CACHE: &str = "cache";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsPaths {
    app_data: PathBuf,
    cache: PathBuf,
    host_data: PathBuf,
}

impl WindowsPaths {
    pub fn new(local_app_data: &Path, program_data: &Path) -> Self {
        let app_data = local_app_data.join(PRODUCT);
        Self {
            cache: app_data.join(CACHE),
            app_data,
            host_data: program_data.join(PRODUCT),
        }
    }

    pub fn from_env() -> Result<Self, WindowsError> {
        Self::from_vars(std::env::var_os("LOCALAPPDATA"), std::env::var_os("ProgramData"))
    }

    fn from_vars(
        local_app_data: Option<OsString>,
        program_data: Option<OsString>,
    ) -> Result<Self, WindowsError> {
        let local_app_data = present(local_app_data, "%LOCALAPPDATA%")?;
        let program_data = present(program_data, "%ProgramData%")?;
        Ok(Self::new(Path::new(&local_app_data), Path::new(&program_data)))
    }
}

impl Paths for WindowsPaths {
    fn app_data(&self) -> &Path {
        &self.app_data
    }

    fn cache(&self) -> &Path {
        &self.cache
    }

    fn host_data(&self) -> &Path {
        &self.host_data
    }

    #[cfg(windows)]
    fn free_bytes(&self, folder: &Path) -> Option<u64> {
        volume_free_bytes(folder)
    }
}

#[cfg(windows)]
fn volume_free_bytes(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;

    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    disk_free_space(&wide, &mut available).ok()?;
    Some(available)
}

#[cfg(windows)]
fn disk_free_space(folder: &[u16], available: &mut u64) -> windows::core::Result<()> {
    unsafe {
        windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            windows::core::PCWSTR(folder.as_ptr()),
            Some(available),
            None,
            None,
        )
    }
}

fn present(value: Option<OsString>, name: &'static str) -> Result<OsString, WindowsError> {
    value
        .filter(|value| !value.is_empty())
        .ok_or(WindowsError::Unavailable(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: &str = r"C:\Users\alice\AppData\Local";
    const PROGRAM: &str = r"C:\ProgramData";

    #[test]
    fn viewer_data_and_cache_live_under_local_app_data_and_host_data_under_program_data() {
        let paths = WindowsPaths::new(Path::new(LOCAL), Path::new(PROGRAM));

        assert_eq!(paths.app_data(), Path::new(LOCAL).join("OpenRemote"));
        assert_eq!(paths.cache(), Path::new(LOCAL).join("OpenRemote").join("cache"));
        assert_eq!(paths.host_data(), Path::new(PROGRAM).join("OpenRemote"));
    }

    #[test]
    fn the_environment_supplies_both_base_folders() {
        let paths = WindowsPaths::from_vars(Some(LOCAL.into()), Some(PROGRAM.into()));

        assert_eq!(paths, Ok(WindowsPaths::new(Path::new(LOCAL), Path::new(PROGRAM))));
    }

    #[test]
    #[cfg(windows)]
    fn an_existing_folder_has_known_free_space_and_a_missing_one_does_not() {
        let folder = std::env::temp_dir();
        let paths = WindowsPaths::new(Path::new(LOCAL), Path::new(PROGRAM));
        assert!(paths.free_bytes(&folder).is_some_and(|free| free > 0));
        assert_eq!(
            paths.free_bytes(&folder.join("openremote-folder-that-does-not-exist")),
            None
        );
    }

    #[test]
    fn a_missing_or_empty_base_folder_is_unavailable() {
        let cases = [
            (None, Some(PROGRAM), "%LOCALAPPDATA%"),
            (Some(""), Some(PROGRAM), "%LOCALAPPDATA%"),
            (Some(LOCAL), None, "%ProgramData%"),
            (Some(LOCAL), Some(""), "%ProgramData%"),
        ];
        for (local, program, missing) in cases {
            let result = WindowsPaths::from_vars(local.map(OsString::from), program.map(OsString::from));
            assert_eq!(
                result,
                Err(WindowsError::Unavailable(missing)),
                "{local:?} {program:?}"
            );
        }
    }
}
