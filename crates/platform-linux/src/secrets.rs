use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

use openremote_store::{SecretStore, StoreError, write_atomic};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSecretStore {
    dir: PathBuf,
}

impl FileSecretStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path(&self, name: &str) -> Result<PathBuf, StoreError> {
        if valid_name(name) {
            Ok(self.dir.join(name))
        } else {
            Err(StoreError::Secret(Box::new(io::Error::new(
                io::ErrorKind::InvalidInput,
                "secret names are letters, digits, dot, dash and underscore",
            ))))
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_owned(),
        source,
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let path = self.path(name)?;
        match fs::read(&path) {
            Ok(secret) => Ok(Some(secret)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_error(&path)(error)),
        }
    }

    fn put(&self, name: &str, secret: &[u8]) -> Result<(), StoreError> {
        let path = self.path(name)?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(io_error(&self.dir))?;
        write_atomic(&path, secret)
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        let path = self.path(name)?;
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(io_error(&path)(error)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn secrets_round_trip_through_owner_only_files() {
        let root = tempfile::tempdir().unwrap();
        let store = FileSecretStore::new(root.path().join("secrets"));
        assert_eq!(store.get("host-key").unwrap(), None);
        store.put("host-key", b"fake key bytes").unwrap();
        assert_eq!(store.get("host-key").unwrap(), Some(b"fake key bytes".to_vec()));
        assert_eq!(mode(&root.path().join("secrets")), 0o700);
        assert_eq!(mode(&root.path().join("secrets/host-key")), 0o600);
    }

    #[test]
    fn deleting_removes_the_secret_and_tolerates_absence() {
        let root = tempfile::tempdir().unwrap();
        let store = FileSecretStore::new(root.path());
        store.put("device-key", b"x").unwrap();
        store.delete("device-key").unwrap();
        store.delete("device-key").unwrap();
        assert_eq!(store.get("device-key").unwrap(), None);
    }

    #[test]
    fn names_that_could_escape_the_directory_are_refused() {
        for name in ["", "../host-key", "a/b", ".hidden", "with space"] {
            assert!(!valid_name(name), "{name:?}");
        }
        for name in ["host-key", "portal.restore_token", "Device_1"] {
            assert!(valid_name(name), "{name:?}");
        }
        let store = FileSecretStore::new("/nonexistent");
        assert!(matches!(store.get("../x"), Err(StoreError::Secret(_))));
    }
}
