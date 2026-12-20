use std::path::PathBuf;

use super::little_endian::{u32_at, utf16_units};

const FILES_OFFSET: u32 = 20;
const POINT_AND_NON_CLIENT: [u8; 12] = [0; 12];
const WIDE: u32 = 1;
const WIDE_FLAG_AT: usize = 16;

pub(crate) fn encode(paths: &[PathBuf]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&FILES_OFFSET.to_le_bytes());
    bytes.extend_from_slice(&POINT_AND_NON_CLIENT);
    bytes.extend_from_slice(&WIDE.to_le_bytes());
    for path in paths {
        bytes.extend(
            path.to_string_lossy()
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes),
        );
    }
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Vec<PathBuf>> {
    let offset = usize::try_from(u32_at(bytes, 0)?).ok()?;
    if u32_at(bytes, WIDE_FLAG_AT)? == 0 {
        return None;
    }
    let units: Vec<u16> = utf16_units(bytes.get(offset..)?).collect();
    Some(
        units
            .split(|&unit| unit == 0)
            .take_while(|name| !name.is_empty())
            .map(|name| PathBuf::from(String::from_utf16_lossy(name)))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn the_header_marks_a_wide_list_right_after_it() {
        let bytes = encode(&paths(&["C:\\a"]));
        assert_eq!(u32_at(&bytes, 0), Some(20));
        assert_eq!(u32_at(&bytes, 16), Some(1));
        assert_eq!(&bytes[20..], [b'C', 0, b':', 0, b'\\', 0, b'a', 0, 0, 0, 0, 0]);
    }

    #[test]
    fn file_lists_round_trip() {
        let cases = [
            paths(&[]),
            paths(&["C:\\Users\\alice\\report.pdf"]),
            paths(&[
                "C:\\사진\\여름.png",
                "D:\\notes.txt",
                "\\\\server\\share\\a b.txt",
            ]),
        ];
        for list in cases {
            assert_eq!(decode(&encode(&list)), Some(list.clone()), "{list:?}");
        }
    }

    #[test]
    fn the_list_is_found_through_its_offset() {
        let mut bytes = encode(&paths(&["C:\\x.txt"]));
        bytes.splice(20..20, [0xaa; 8]);
        bytes[0] = 28;
        assert_eq!(decode(&bytes), Some(paths(&["C:\\x.txt"])));
    }

    #[test]
    fn narrow_or_truncated_lists_are_not_read() {
        let mut narrow = encode(&paths(&["C:\\x.txt"]));
        narrow[16] = 0;
        let mut beyond = encode(&paths(&["C:\\x.txt"]));
        beyond[0] = 200;
        for bytes in [narrow, beyond, vec![20, 0, 0]] {
            assert_eq!(decode(&bytes), None, "{bytes:?}");
        }
    }
}
