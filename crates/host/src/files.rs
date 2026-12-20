use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use openremote_media::Role;
use openremote_proto::wire::{FileEntry, FileList, FileOfferAnswer, FileRefusal};

const FORBIDDEN: &[char] = &['<', '>', ':', '"', '\\', '|', '?', '*'];
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn safe_path(path: &str) -> Option<Vec<String>> {
    if path.starts_with('/') || path.contains('\\') || has_drive(path) {
        return None;
    }
    let components: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if components.is_empty() || components.iter().any(|part| matches!(*part, "." | "..")) {
        return None;
    }
    components.into_iter().map(safe_component).collect()
}

fn unique_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    (2..=u32::MAX)
        .map(|n| format!("{stem} ({n}){extension}"))
        .find(|candidate| !taken(candidate))
        .unwrap_or_else(|| name.to_owned())
}

pub(crate) fn answer_offer(role: Role, downloads: bool, files: &FileList) -> FileOfferAnswer {
    let refusal = if role != Role::Control {
        Some(FileRefusal::NotAllowed)
    } else if !downloads {
        Some(FileRefusal::Unavailable)
    } else if files.entries.iter().all(|entry| safe_path(&entry.path).is_none()) {
        Some(FileRefusal::InvalidName)
    } else {
        None
    };
    answer(files.transfer_id, refusal)
}

pub(crate) fn answer_room(files: &FileList, queued_bytes: u64, free_bytes: Option<u64>) -> FileOfferAnswer {
    let needed = bytes_to_write(&files.entries).saturating_add(queued_bytes);
    let refusal = free_bytes
        .is_some_and(|free| needed > free)
        .then_some(FileRefusal::NoSpace);
    answer(files.transfer_id, refusal)
}

pub(crate) fn bytes_to_write(entries: &[FileEntry]) -> u64 {
    entries
        .iter()
        .filter(|entry| !entry.directory && safe_path(&entry.path).is_some())
        .fold(0, |sum, entry| sum.saturating_add(entry.size))
}

fn answer(transfer_id: u64, refusal: Option<FileRefusal>) -> FileOfferAnswer {
    FileOfferAnswer {
        transfer_id,
        accepted: refusal.is_none(),
        refusal: refusal.map_or(0, |refusal| refusal as i32),
    }
}

pub(crate) fn plan(entries: &[FileEntry], folder: &Path, present: &[String]) -> Vec<Option<PathBuf>> {
    let mut taken: BTreeSet<String> = present.iter().map(|name| name.to_lowercase()).collect();
    let mut renamed: BTreeMap<String, String> = BTreeMap::new();
    entries
        .iter()
        .map(|entry| {
            let parts = safe_path(&entry.path)?;
            let (top, rest) = parts.split_first()?;
            let top = renamed.entry(top.clone()).or_insert_with(|| {
                let unique = unique_name(top, |name| taken.contains(&name.to_lowercase()));
                taken.insert(unique.to_lowercase());
                unique
            });
            Some(rest.iter().fold(folder.join(top), |path, part| path.join(part)))
        })
        .collect()
}

fn safe_component(part: &str) -> Option<String> {
    let replaced: String = part
        .chars()
        .map(|c| {
            if FORBIDDEN.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed.split('.').next().unwrap_or_default();
    if RESERVED
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(base))
    {
        return Some(format!("_{trimmed}"));
    }
    Some(trimmed.to_owned())
}

fn has_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, directory: bool) -> FileEntry {
        FileEntry {
            path: path.to_owned(),
            size: 1,
            directory,
        }
    }

    fn offer(paths: &[&str]) -> FileList {
        FileList {
            transfer_id: 9,
            entries: paths.iter().map(|path| entry(path, false)).collect(),
        }
    }

    #[test]
    fn relative_paths_are_kept_component_by_component() {
        assert_eq!(
            safe_path("photos/2026/beach.png"),
            Some(vec![
                "photos".to_owned(),
                "2026".to_owned(),
                "beach.png".to_owned()
            ])
        );
    }

    #[test]
    fn traversal_and_absolute_paths_are_refused() {
        for path in [
            "../secret",
            "a/../../b",
            "/etc/passwd",
            "C:/Windows",
            "a\\b",
            "",
            "./",
            ".",
        ] {
            assert_eq!(safe_path(path), None, "{path}");
        }
    }

    #[test]
    fn characters_and_names_some_systems_forbid_are_replaced() {
        let cases = [
            ("report: final?.pdf", "report_ final_.pdf"),
            ("trailing dots...", "trailing dots"),
            ("CON.txt", "_CON.txt"),
            ("nul", "_nul"),
            ("tab\there", "tab_here"),
            ("한글 파일.hwp", "한글 파일.hwp"),
        ];
        for (raw, expected) in cases {
            assert_eq!(safe_path(raw), Some(vec![expected.to_owned()]), "{raw}");
        }
        assert_eq!(safe_path("..."), None);
    }

    #[test]
    fn a_taken_name_gets_the_first_free_number_before_its_extension() {
        let existing = ["notes.txt", "notes (2).txt", "archive", ".profile"];
        let taken = |name: &str| existing.contains(&name);
        assert_eq!(unique_name("notes.txt", taken), "notes (3).txt");
        assert_eq!(unique_name("archive", taken), "archive (2)");
        assert_eq!(unique_name(".profile", taken), ".profile (2)");
        assert_eq!(unique_name("fresh.png", taken), "fresh.png");
    }

    #[test]
    fn a_plan_renames_only_top_level_names_already_in_the_folder_ignoring_case() {
        let folder = Path::new("/downloads");
        let entries = [
            entry("Photos", true),
            entry("Photos/beach.png", false),
            entry("notes.txt", false),
            entry("../escape.txt", false),
            entry("fresh.bin", false),
        ];
        let present = ["photos".to_owned(), "NOTES.TXT".to_owned()];
        assert_eq!(
            plan(&entries, folder, &present),
            [
                Some(folder.join("Photos (2)")),
                Some(folder.join("Photos (2)").join("beach.png")),
                Some(folder.join("notes (2).txt")),
                None,
                Some(folder.join("fresh.bin")),
            ]
        );
    }

    #[test]
    fn names_within_one_offer_do_not_collide_and_children_follow_their_folder() {
        let folder = Path::new("/downloads");
        let entries = [
            entry("a.txt", false),
            entry("A.txt", false),
            entry("docs", true),
            entry("docs/a.txt", false),
        ];
        assert_eq!(
            plan(&entries, folder, &[]),
            [
                Some(folder.join("a.txt")),
                Some(folder.join("A (2).txt")),
                Some(folder.join("docs")),
                Some(folder.join("docs").join("a.txt")),
            ]
        );
    }

    #[test]
    fn file_offers_are_answered_by_role_then_availability_then_names() {
        let cases = [
            (Role::View, true, offer(&["a.txt"]), Some(FileRefusal::NotAllowed)),
            (
                Role::Control,
                false,
                offer(&["a.txt"]),
                Some(FileRefusal::Unavailable),
            ),
            (
                Role::Control,
                true,
                offer(&["../a", "/b"]),
                Some(FileRefusal::InvalidName),
            ),
            (Role::Control, true, offer(&["../a", "b.txt"]), None),
        ];
        for (role, downloads, files, refusal) in cases {
            let answer = answer_offer(role, downloads, &files);
            assert_eq!(answer.transfer_id, 9);
            assert_eq!(answer.accepted, refusal.is_none());
            assert_eq!(answer.refusal, refusal.map_or(0, |refusal| refusal as i32));
        }
    }

    #[test]
    fn only_files_that_will_be_written_count_toward_the_space_an_offer_needs() {
        let entries = [
            FileEntry {
                size: 4_000,
                ..entry("photos", true)
            },
            FileEntry {
                size: 300,
                ..entry("photos/beach.png", false)
            },
            FileEntry {
                size: 50,
                ..entry("../escape.txt", false)
            },
            FileEntry {
                size: 20,
                ..entry("notes.txt", false)
            },
        ];
        assert_eq!(bytes_to_write(&entries), 320);
    }

    #[test]
    fn an_offer_is_refused_for_space_only_when_it_and_the_queued_uploads_exceed_known_free_space() {
        let files = FileList {
            transfer_id: 9,
            entries: vec![FileEntry {
                size: 1_000,
                ..entry("video.mov", false)
            }],
        };
        let cases = [
            (0, Some(1_000), None),
            (0, Some(999), Some(FileRefusal::NoSpace)),
            (500, Some(1_400), Some(FileRefusal::NoSpace)),
            (500, Some(1_500), None),
            (u64::MAX, None, None),
        ];
        for (queued, free, refusal) in cases {
            let answer = answer_room(&files, queued, free);
            assert_eq!(answer.transfer_id, 9);
            assert_eq!(answer.accepted, refusal.is_none(), "{queued} {free:?}");
            assert_eq!(answer.refusal, refusal.map_or(0, |refusal| refusal as i32));
        }
    }
}
