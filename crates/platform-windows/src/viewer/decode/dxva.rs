pub(crate) const UNUSED_ENTRY: u8 = 0xff;

const INDEX_MASK: u8 = 0x7f;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C, packed)]
pub(crate) struct SliceShort {
    pub(crate) location: u32,
    pub(crate) size: u32,
    pub(crate) bad_slice_chopping: u16,
}

pub(crate) fn picture_entry(slot: usize, flag: bool) -> u8 {
    let index = u8::try_from(slot).map_or(INDEX_MASK, |index| index & INDEX_MASK);
    index | (u8::from(flag) << 7)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct BitFields {
    value: u32,
    offset: u32,
}

impl BitFields {
    pub(crate) fn field(self, value: u32, width: u32) -> Self {
        let mask = 1_u32.checked_shl(width).map_or(u32::MAX, |limit| limit - 1);
        Self {
            value: self.value | (value & mask).checked_shl(self.offset).unwrap_or(0),
            offset: self.offset + width,
        }
    }

    pub(crate) fn flag(self, on: bool) -> Self {
        self.field(u32::from(on), 1)
    }

    pub(crate) fn word(self) -> u32 {
        self.value
    }

    pub(crate) fn half_word(self) -> u16 {
        u16::try_from(self.value & u32::from(u16::MAX)).unwrap_or(u16::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slice_control_entries_are_ten_packed_bytes() {
        assert_eq!(size_of::<SliceShort>(), 10);
        assert_eq!(std::mem::offset_of!(SliceShort, size), 4);
        assert_eq!(std::mem::offset_of!(SliceShort, bad_slice_chopping), 8);
    }

    #[test]
    fn picture_entries_carry_a_seven_bit_index_and_a_flag() {
        let cases = [
            (0, false, 0x00),
            (5, false, 0x05),
            (5, true, 0x85),
            (126, true, 0xfe),
            (300, false, 0x7f),
        ];
        for (slot, flag, expected) in cases {
            assert_eq!(picture_entry(slot, flag), expected, "{slot} {flag}");
        }
    }

    #[test]
    fn bit_fields_fill_from_the_least_significant_bit() {
        let fields = BitFields::default()
            .field(1, 2)
            .flag(true)
            .field(0b101, 3)
            .field(0xff, 2);
        assert_eq!(fields.word(), 0xed);
        assert_eq!(fields.half_word(), 0xed);
    }

    #[test]
    fn values_wider_than_their_field_are_masked() {
        assert_eq!(BitFields::default().field(0b111, 2).flag(false).word(), 0b011);
    }
}
