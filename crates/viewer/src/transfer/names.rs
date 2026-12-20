const FORBIDDEN: &[char] = &['<', '>', ':', '"', '|', '?', '*', '\\', '/'];
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub(crate) fn safe_relative(path: &str) -> Option<Vec<String>> {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if drive || path.starts_with(['/', '\\']) {
        return None;
    }
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    if parts.is_empty() || parts.iter().any(|&part| part == ".." || part == ".") {
        return None;
    }
    Some(parts.into_iter().map(safe_component).collect())
}

pub(crate) fn safe_component(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| {
            if c.is_control() || FORBIDDEN.contains(&c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced.trim_end_matches(['.', ' ']);
    let name = if trimmed.is_empty() { "_" } else { trimmed };
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    if RESERVED
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(stem))
    {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

pub(crate) fn unique_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    (2..=u32::MAX)
        .map(|n| format!("{stem} ({n}){extension}"))
        .find(|candidate| !taken(candidate))
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_keep_their_folders() {
        assert_eq!(
            safe_relative("Photos/2026/beach.png"),
            Some(vec!["Photos".into(), "2026".into(), "beach.png".into()])
        );
        assert_eq!(safe_relative("a\\b.txt"), Some(vec!["a".into(), "b.txt".into()]));
    }

    #[test]
    fn climbing_out_and_absolute_paths_are_refused() {
        for path in [
            "../secret",
            "a/../../b",
            "/etc/passwd",
            "\\\\server\\share",
            "C:\\Windows",
            "c:x",
            "./a",
            "",
        ] {
            assert_eq!(safe_relative(path), None, "{path}");
        }
    }

    #[test]
    fn names_the_os_forbids_are_rewritten() {
        assert_eq!(safe_component("a<b>c:d\"e|f?g*h"), "a_b_c_d_e_f_g_h");
        assert_eq!(safe_component("tab\there"), "tab_here");
        assert_eq!(safe_component("report. . "), "report");
        assert_eq!(safe_component("..."), "_");
        assert_eq!(safe_component("CON"), "_CON");
        assert_eq!(safe_component("com1.txt"), "_com1.txt");
        assert_eq!(safe_component("console.txt"), "console.txt");
        assert_eq!(safe_component("사진.png"), "사진.png");
    }

    #[test]
    fn taken_names_get_a_number_before_the_extension() {
        let taken = ["notes.txt", "notes (2).txt", "archive"];
        let is_taken = |name: &str| taken.contains(&name);
        assert_eq!(unique_name("notes.txt", is_taken), "notes (3).txt");
        assert_eq!(unique_name("archive", is_taken), "archive (2)");
        assert_eq!(unique_name("fresh.txt", is_taken), "fresh.txt");
        assert_eq!(unique_name(".profile", |name| name == ".profile"), ".profile (2)");
    }
}
