use std::io;

use anyhow::Result;
use flate2::{Compression, write::GzEncoder};

const AR_MAGIC: &[u8] = b"!<arch>\n";
const AR_FILE_MODE: &str = "100644";
const DIRECTORY_MODE: u32 = 0o755;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Directory(String),
    File { path: String, data: Vec<u8>, mode: u32 },
}

pub(crate) fn tar_gz(items: &[Item], mtime: u64) -> Result<Vec<u8>> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::best()));
    for item in items {
        let mut header = tar::Header::new_gnu();
        header.set_uid(0);
        header.set_gid(0);
        header.set_username("root")?;
        header.set_groupname("root")?;
        header.set_mtime(mtime);
        match item {
            Item::Directory(path) => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_mode(DIRECTORY_MODE);
                header.set_size(0);
                builder.append_data(&mut header, format!("{path}/"), io::empty())?;
            }
            Item::File { path, data, mode } => {
                header.set_entry_type(tar::EntryType::Regular);
                header.set_mode(*mode);
                header.set_size(u64::try_from(data.len())?);
                builder.append_data(&mut header, path, data.as_slice())?;
            }
        }
    }
    Ok(builder.into_inner()?.finish()?)
}

pub(crate) fn ar(members: &[(&str, &[u8])], mtime: u64) -> Vec<u8> {
    let mut out = AR_MAGIC.to_vec();
    for (name, data) in members {
        let header = format!(
            "{name:<16}{mtime:<12}{owner:<6}{group:<6}{AR_FILE_MODE:<8}{size:<10}`\n",
            owner = 0,
            group = 0,
            size = data.len()
        );
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(b'\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use flate2::read::GzDecoder;

    use super::*;

    #[test]
    fn ar_members_have_sixty_byte_headers_and_even_padding() {
        let archive = ar(&[("debian-binary", b"2.0\n"), ("odd", b"abc")], 0);
        assert!(archive.starts_with(AR_MAGIC));
        let first = &archive[8..68];
        assert_eq!(&first[..16], b"debian-binary   ");
        assert_eq!(&first[48..58], b"4         ");
        assert_eq!(&first[58..], b"`\n");
        assert_eq!(&archive[68..72], b"2.0\n");
        assert_eq!(archive.len(), 8 + 60 + 4 + 60 + 3 + 1);
        assert_eq!(archive.last(), Some(&b'\n'));
    }

    #[test]
    fn the_same_items_always_make_the_same_bytes() {
        let items = vec![
            Item::Directory("usr".to_owned()),
            Item::File {
                path: "usr/a".to_owned(),
                data: b"hello".to_vec(),
                mode: 0o644,
            },
        ];
        assert_eq!(tar_gz(&items, 7).unwrap(), tar_gz(&items, 7).unwrap());
    }

    #[test]
    fn tar_entries_are_owned_by_root_with_the_given_modes() {
        let items = vec![
            Item::Directory("usr".to_owned()),
            Item::File {
                path: "usr/run".to_owned(),
                data: b"#!".to_vec(),
                mode: 0o755,
            },
        ];
        let mut tar = Vec::new();
        GzDecoder::new(tar_gz(&items, 42).unwrap().as_slice())
            .read_to_end(&mut tar)
            .unwrap();
        let mut archive = tar::Archive::new(tar.as_slice());
        let entries: Vec<(String, u32, u64, u64)> = archive
            .entries()
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let header = entry.header();
                (
                    entry.path().unwrap().to_string_lossy().into_owned(),
                    header.mode().unwrap(),
                    header.uid().unwrap(),
                    header.mtime().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            entries,
            vec![
                ("usr/".to_owned(), 0o755, 0, 42),
                ("usr/run".to_owned(), 0o755, 0, 42),
            ]
        );
    }
}
