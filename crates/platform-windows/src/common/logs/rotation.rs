pub(crate) fn file_name(stem: &str, generation: usize) -> String {
    if generation == 0 {
        format!("{stem}.log")
    } else {
        format!("{stem}.{generation}.log")
    }
}

pub(crate) fn needs_rotation(written: u64, incoming: usize, max_bytes: u64) -> bool {
    let incoming = u64::try_from(incoming).unwrap_or(u64::MAX);
    written > 0 && written.saturating_add(incoming) > max_bytes
}

pub(crate) fn shifts(stem: &str, keep: usize) -> Vec<(String, String)> {
    (0..keep.saturating_sub(1))
        .rev()
        .map(|generation| (file_name(stem, generation), file_name(stem, generation + 1)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_file_has_no_number_and_older_files_count_up() {
        assert_eq!(file_name("openremote", 0), "openremote.log");
        assert_eq!(file_name("openremote", 1), "openremote.1.log");
        assert_eq!(file_name("openremote", 4), "openremote.4.log");
    }

    #[test]
    fn a_file_rotates_only_when_the_next_line_would_overflow_it() {
        let cases = [
            (0, 100, 8, false),
            (4, 4, 8, false),
            (4, 5, 8, true),
            (8, 0, 8, false),
            (9, 1, 8, true),
        ];
        for (written, incoming, max_bytes, expected) in cases {
            assert_eq!(
                needs_rotation(written, incoming, max_bytes),
                expected,
                "{written} + {incoming} against {max_bytes}"
            );
        }
    }

    #[test]
    fn rotation_shifts_every_kept_file_one_generation_older_starting_with_the_oldest() {
        let names = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
                .collect()
        };
        let cases = [
            (
                5,
                names(&[
                    ("app.3.log", "app.4.log"),
                    ("app.2.log", "app.3.log"),
                    ("app.1.log", "app.2.log"),
                    ("app.log", "app.1.log"),
                ]),
            ),
            (2, names(&[("app.log", "app.1.log")])),
            (1, Vec::new()),
            (0, Vec::new()),
        ];
        for (keep, expected) in cases {
            assert_eq!(shifts("app", keep), expected, "keep {keep}");
        }
    }
}
