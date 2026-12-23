use std::fs;
use std::io::{self, Write};
use std::path::Path;

use tempfile::NamedTempFile;

use crate::StoreError;

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let dir = parent_dir(path);
    fs::create_dir_all(dir).map_err(StoreError::io(dir))?;
    let mut temp = NamedTempFile::new_in(dir).map_err(StoreError::io(dir))?;
    temp.write_all(bytes).map_err(StoreError::io(path))?;
    temp.as_file().sync_all().map_err(StoreError::io(path))?;
    let written = temp
        .into_temp_path()
        .keep()
        .map_err(|failed| StoreError::io(path)(failed.error))?;
    replace(&written, path).map_err(StoreError::io(path))
}

fn replace(written: &Path, path: &Path) -> io::Result<()> {
    fs::rename(written, path).inspect_err(|_| {
        let _ = fs::remove_file(written);
    })
}

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn writes_the_bytes_and_creates_missing_parent_directories() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("viewer/deep/hosts.json");

        write_atomic(&path, b"first").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"first");
    }

    #[test]
    fn replaces_existing_content_and_leaves_no_temporary_files_behind() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("settings.json");
        write_atomic(&path, b"old content that is longer").unwrap();

        write_atomic(&path, b"new").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(entries(root.path()), vec!["settings.json".to_owned()]);
    }

    #[test]
    fn replaces_a_file_that_someone_is_reading() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("hosts.json");
        write_atomic(&path, b"old").unwrap();
        let mut reader = fs::File::open(&path).unwrap();

        write_atomic(&path, b"new").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(io::read_to_string(&mut reader).unwrap(), "old");
    }

    #[test]
    fn a_failed_replacement_leaves_no_temporary_files_behind() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("hosts.json");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("inside"), b"").unwrap();

        assert!(write_atomic(&folder, b"new").is_err());

        assert_eq!(entries(root.path()), vec!["hosts.json".to_owned()]);
    }

    #[test]
    fn reports_the_path_when_the_parent_is_a_file() {
        let root = tempfile::tempdir().unwrap();
        let blocker = root.path().join("blocker");
        fs::write(&blocker, b"").unwrap();

        let error = write_atomic(&blocker.join("hosts.json"), b"x").unwrap_err();

        assert!(matches!(error, StoreError::Io { path, .. } if path == blocker));
    }
}
