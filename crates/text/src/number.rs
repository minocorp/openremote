use crate::words::Words;

const SIZES: [(u64, &str); 3] = [
    (1_000_000_000, "size.gigabytes"),
    (1_000_000, "size.megabytes"),
    (1_000, "size.kilobytes"),
];

pub(crate) fn tenths(value: u64, unit: u64) -> String {
    let unit = u128::from(unit.max(1));
    let tenths = (u128::from(value) * 10 + unit / 2) / unit;
    match (tenths / 10, tenths % 10) {
        (whole, 0) => whole.to_string(),
        (whole, fraction) => format!("{whole}.{fraction}"),
    }
}

pub(crate) fn size(words: Words, bytes: u64) -> String {
    if bytes == 1 {
        return words.get("size.byte");
    }
    SIZES.into_iter().find(|(unit, _)| bytes >= *unit).map_or_else(
        || words.fill("size.bytes", &[("value", &bytes.to_string())]),
        |(unit, key)| words.fill(key, &[("value", &tenths(bytes, unit))]),
    )
}

pub(crate) fn milliseconds(words: Words, micros: u64) -> String {
    words.fill(
        "session.connection.milliseconds",
        &[("value", &tenths(micros, 1_000))],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Language;

    #[test]
    fn tenths_round_to_one_decimal_and_drop_a_trailing_zero() {
        let cases = [
            (0, 1_000, "0"),
            (1_500, 1_000, "1.5"),
            (1_449, 1_000, "1.4"),
            (1_450, 1_000, "1.5"),
            (12_000, 1_000, "12"),
            (999_960, 1_000, "1000"),
            (7, 0, "7"),
        ];
        for (value, unit, expected) in cases {
            assert_eq!(tenths(value, unit), expected, "{value}/{unit}");
        }
    }

    #[test]
    fn sizes_use_decimal_units_in_both_languages() {
        let cases = [
            (0, "0 bytes", "0바이트"),
            (1, "1 byte", "1바이트"),
            (999, "999 bytes", "999바이트"),
            (1_000, "1 KB", "1KB"),
            (1_234_567, "1.2 MB", "1.2MB"),
            (3_400_000_000, "3.4 GB", "3.4GB"),
        ];
        for (bytes, english, korean) in cases {
            assert_eq!(size(Words(Language::En), bytes), english);
            assert_eq!(size(Words(Language::Ko), bytes), korean);
        }
    }

    #[test]
    fn microseconds_read_as_milliseconds() {
        assert_eq!(milliseconds(Words(Language::En), 4_250), "4.3 ms");
        assert_eq!(milliseconds(Words(Language::Ko), 4_000), "4ms");
    }
}
