pub(crate) fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub(crate) fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub(crate) fn utf16_units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_are_read_little_endian_at_an_offset() {
        let bytes = [0xff, 0x34, 0x12, 0x78, 0x56, 0xfe, 0xff, 0xff, 0xff];
        assert_eq!(u16_at(&bytes, 1), Some(0x1234));
        assert_eq!(u32_at(&bytes, 1), Some(0x5678_1234));
        assert_eq!(i32_at(&bytes, 5), Some(-2));
    }

    #[test]
    fn reads_past_the_end_find_nothing() {
        let bytes = [1, 2, 3];
        assert_eq!(u16_at(&bytes, 2), None);
        assert_eq!(u32_at(&bytes, 0), None);
        assert_eq!(i32_at(&bytes, usize::MAX), None);
    }

    #[test]
    fn utf16_units_ignore_a_dangling_byte() {
        let units: Vec<u16> = utf16_units(&[0x41, 0x00, 0x42, 0xac, 0x07]).collect();
        assert_eq!(units, [0x0041, 0xac42]);
    }
}
