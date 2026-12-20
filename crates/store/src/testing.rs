use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::{Paths, SecretStore, StoreError};

#[derive(Debug, Clone)]
pub struct DirPaths {
    app_data: PathBuf,
    cache: PathBuf,
    host_data: PathBuf,
    free_bytes: Option<u64>,
}

impl DirPaths {
    pub fn new(root: &Path) -> Self {
        Self {
            app_data: root.join("app"),
            cache: root.join("cache"),
            host_data: root.join("host"),
            free_bytes: None,
        }
    }

    #[must_use]
    pub fn with_free_bytes(mut self, free_bytes: Option<u64>) -> Self {
        self.free_bytes = free_bytes;
        self
    }
}

impl Paths for DirPaths {
    fn app_data(&self) -> &Path {
        &self.app_data
    }

    fn cache(&self) -> &Path {
        &self.cache
    }

    fn host_data(&self) -> &Path {
        &self.host_data
    }

    fn free_bytes(&self, _folder: &Path) -> Option<u64> {
        self.free_bytes
    }
}

#[derive(Debug, Default)]
pub struct MemorySecretStore {
    secrets: Mutex<HashMap<String, Vec<u8>>>,
}

impl MemorySecretStore {
    fn secrets(&self) -> MutexGuard<'_, HashMap<String, Vec<u8>>> {
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.secrets().get(name).cloned())
    }

    fn put(&self, name: &str, secret: &[u8]) -> Result<(), StoreError> {
        self.secrets().insert(name.to_owned(), secret.to_vec());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        self.secrets().remove(name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_secret_store_returns_what_was_put_until_it_is_deleted() {
        let store = MemorySecretStore::default();
        assert_eq!(store.get("host-tls-key").unwrap(), None);

        store.put("host-tls-key", b"secret").unwrap();
        assert_eq!(store.get("host-tls-key").unwrap(), Some(b"secret".to_vec()));

        store.delete("host-tls-key").unwrap();
        assert_eq!(store.get("host-tls-key").unwrap(), None);
    }

    #[test]
    fn deleting_a_missing_secret_is_not_an_error() {
        assert!(MemorySecretStore::default().delete("absent").is_ok());
    }

    #[test]
    fn dir_paths_keep_app_cache_and_host_data_apart_under_one_root() {
        let paths = DirPaths::new(Path::new("/fake/root"));

        assert_eq!(paths.app_data(), Path::new("/fake/root/app"));
        assert_eq!(paths.cache(), Path::new("/fake/root/cache"));
        assert_eq!(paths.host_data(), Path::new("/fake/root/host"));
    }

    #[test]
    fn dir_paths_report_the_free_space_they_were_given_and_unknown_otherwise() {
        let folder = Path::new("/fake/root/downloads");
        assert_eq!(DirPaths::new(Path::new("/fake/root")).free_bytes(folder), None);
        let full = DirPaths::new(Path::new("/fake/root")).with_free_bytes(Some(4_096));
        assert_eq!(full.free_bytes(folder), Some(4_096));
    }
}
