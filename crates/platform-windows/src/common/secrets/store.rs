use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};

use openremote_store::{SecretStore, StoreError, write_atomic};
use windows::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
};
use windows_core::HSTRING;

use super::dpapi::{Scope, seal, unseal};
use super::name::{secret_file, staging_file};
use crate::common::security::{HOST_KEY_FILE_SDDL, SecurityDescriptor};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DpapiSecretStore {
    dir: PathBuf,
}

impl DpapiSecretStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
}

impl SecretStore for DpapiSecretStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let path = locate(&self.dir, name)?;
        read(&path)?
            .map(|sealed| unseal(&sealed, name.as_bytes()).map_err(secret_error))
            .transpose()
    }

    fn put(&self, name: &str, secret: &[u8]) -> Result<(), StoreError> {
        let path = locate(&self.dir, name)?;
        let sealed = seal(Scope::User, secret, name.as_bytes()).map_err(secret_error)?;
        write_atomic(&path, &sealed)
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        remove(&locate(&self.dir, name)?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyStore {
    dir: PathBuf,
}

impl HostKeyStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
}

impl SecretStore for HostKeyStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let path = locate(&self.dir, name)?;
        if !path.try_exists().map_err(io_error(&path))? {
            return Ok(None);
        }
        guard(&path)?;
        read(&path)?
            .map(|sealed| unseal(&sealed, name.as_bytes()).map_err(secret_error))
            .transpose()
    }

    fn put(&self, name: &str, secret: &[u8]) -> Result<(), StoreError> {
        let path = locate(&self.dir, name)?;
        let sealed = seal(Scope::Machine, secret, name.as_bytes()).map_err(secret_error)?;
        write_guarded(&path, &sealed)
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        remove(&locate(&self.dir, name)?)
    }
}

fn locate(dir: &Path, name: &str) -> Result<PathBuf, StoreError> {
    secret_file(dir, name).map_err(secret_error)
}

fn secret_error(error: impl std::error::Error + Send + Sync + 'static) -> StoreError {
    StoreError::Secret(Box::new(error))
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_owned(),
        source,
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(path)(error)),
    }
}

fn remove(path: &Path) -> Result<(), StoreError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(io_error(path)(error)),
        _ => Ok(()),
    }
}

fn guard(path: &Path) -> Result<(), StoreError> {
    SecurityDescriptor::from_sddl(HOST_KEY_FILE_SDDL)
        .and_then(|descriptor| descriptor.apply_to_file(path))
        .map_err(secret_error)
}

fn write_guarded(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(io_error(dir))?;
    }
    let staging = staging_file(path);
    remove(&staging)?;
    let written =
        create_guarded(&staging, bytes).and_then(|()| fs::rename(&staging, path).map_err(io_error(path)));
    if written.is_err() {
        fs::remove_file(&staging).ok();
    }
    written
}

fn create_guarded(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let descriptor = SecurityDescriptor::from_sddl(HOST_KEY_FILE_SDDL).map_err(secret_error)?;
    let attributes = descriptor.attributes();
    let handle = unsafe {
        CreateFileW(
            &HSTRING::from(path),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            Some(&raw const attributes),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(|error| io_error(path)(io::Error::from(error)))?;
    let mut file = unsafe { File::from_raw_handle(handle.0) };
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(io_error(path))
}
