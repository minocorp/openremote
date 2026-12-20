use std::fs;
use std::io::Write;
use std::path::Path;

use tempfile::NamedTempFile;

use crate::StoreError;

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let dir = parent_dir(path);
    fs::create_dir_all(dir).map_err(StoreError::io(dir))?;
    let mut temp = NamedTempFile::new_in(dir).map_err(StoreError::io(dir))?;
    temp.write_all(bytes).map_err(StoreError::io(path))?;
    temp.as_file().sync_all().map_err(StoreError::io(path))?;
    temp.persist(path)
        .map_err(|failed| StoreError::io(path)(failed.error))?;
    Ok(())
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
    fn reports_the_path_when_the_parent_is_a_file() {
        let root = tempfile::tempdir().unwrap();
        let blocker = root.path().join("blocker");
        fs::write(&blocker, b"").unwrap();

        let error = write_atomic(&blocker.join("hosts.json"), b"x").unwrap_err();

        assert!(matches!(error, StoreError::Io { path, .. } if path == blocker));
    }
}
