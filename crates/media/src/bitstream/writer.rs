#[derive(Debug, Default, Clone)]
pub struct BitWriter {
    bytes: Vec<u8>,
    current: u8,
    filled: u32,
}

impl BitWriter {
    pub fn bits(&mut self, value: u32, count: u32) {
        for shift in (0..count).rev() {
            self.bit(value.checked_shr(shift).unwrap_or(0) & 1 == 1);
        }
    }

    pub fn flag(&mut self, on: bool) {
        self.bit(on);
    }

    pub fn ue(&mut self, value: u32) {
        let code = u64::from(value) + 1;
        let length = 64 - code.leading_zeros();
        for _ in 1..length {
            self.bit(false);
        }
        for shift in (0..length).rev() {
            self.bit((code >> shift) & 1 == 1);
        }
    }

    pub fn se(&mut self, value: i32) {
        let magnitude = value.unsigned_abs();
        let code = if value > 0 {
            magnitude * 2 - 1
        } else {
            magnitude * 2
        };
        self.ue(code);
    }

    pub fn trailing_bits(&mut self) {
        self.bit(true);
        while !self.is_byte_aligned() {
            self.bit(false);
        }
    }

    pub fn into_rbsp(mut self) -> Vec<u8> {
        if !self.is_byte_aligned() {
            self.bytes.push(self.current << (8 - self.filled));
        }
        self.bytes
    }

    fn is_byte_aligned(&self) -> bool {
        self.filled == 0
    }

    fn bit(&mut self, on: bool) {
        self.current = (self.current << 1) | u8::from(on);
        self.filled += 1;
        if self.filled == 8 {
            self.bytes.push(self.current);
            self.current = 0;
            self.filled = 0;
        }
    }
}

pub fn with_emulation_prevention(rbsp: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(rbsp.len() + rbsp.len() / 64);
    let mut zeros = 0;
    for &byte in rbsp {
        if zeros >= 2 && byte <= 3 {
            escaped.push(3);
            zeros = 0;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        escaped.push(byte);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitstream::reader::{BitReader, without_emulation_prevention};

    #[test]
    fn written_fields_read_back_unchanged() {
        let mut writer = BitWriter::default();
        writer.bits(0b101, 3);
        writer.flag(true);
        writer.ue(0);
        writer.ue(7);
        writer.ue(65_535);
        writer.se(-3);
        writer.se(4);
        writer.bits(0xdead_beef, 32);
        writer.trailing_bits();
        let rbsp = writer.into_rbsp();
        let mut reader = BitReader::new(&rbsp);
        assert_eq!(reader.bits(3), Some(0b101));
        assert_eq!(reader.flag(), Some(true));
        assert_eq!(reader.ue(), Some(0));
        assert_eq!(reader.ue(), Some(7));
        assert_eq!(reader.ue(), Some(65_535));
        assert_eq!(reader.se(), Some(-3));
        assert_eq!(reader.se(), Some(4));
        assert_eq!(reader.bits(32), Some(0xdead_beef));
        assert!(!reader.more_rbsp_data());
    }

    #[test]
    fn exp_golomb_codes_round_trip_across_the_whole_range() {
        let values = [0, 1, 2, 6, 7, 254, 255, 65_535, 1 << 20, u32::MAX - 1];
        let mut writer = BitWriter::default();
        for value in values {
            writer.ue(value);
        }
        let mut reader = BitReader::new(&writer.into_rbsp());
        for value in values {
            assert_eq!(reader.ue(), Some(value));
        }
    }

    #[test]
    fn signed_values_use_the_zigzag_mapping() {
        let mut writer = BitWriter::default();
        for value in [0, 1, -1, 2, -2] {
            writer.se(value);
        }
        let mut reader = BitReader::new(&writer.into_rbsp());
        let mapped: Vec<u32> = (0..5).filter_map(|_| reader.ue()).collect();
        assert_eq!(mapped, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn fields_wider_than_the_value_are_padded_with_leading_zeros() {
        let mut writer = BitWriter::default();
        writer.bits(1, 40);
        assert_eq!(writer.into_rbsp(), vec![0, 0, 0, 0, 1]);
    }

    #[test]
    fn trailing_bits_end_with_a_stop_bit_and_zero_padding() {
        let cases: [(u32, u32, &[u8]); 3] = [
            (0b11, 2, &[0b1110_0000]),
            (0b101, 3, &[0b1011_0000]),
            (0xab, 8, &[0xab, 0x80]),
        ];
        for (value, count, rbsp) in cases {
            let mut writer = BitWriter::default();
            writer.bits(value, count);
            writer.trailing_bits();
            assert_eq!(writer.into_rbsp(), rbsp, "{value:#b}");
        }
    }

    #[test]
    fn an_unfinished_byte_is_padded_with_zeros_without_a_stop_bit() {
        let mut writer = BitWriter::default();
        writer.bits(0b11, 2);
        assert_eq!(writer.into_rbsp(), vec![0b1100_0000]);
    }

    #[test]
    fn start_code_patterns_are_escaped_and_unescape_to_the_original() {
        let cases: [(&[u8], &[u8]); 5] = [
            (&[0, 0, 1], &[0, 0, 3, 1]),
            (&[0, 0, 0, 0], &[0, 0, 3, 0, 0]),
            (&[0, 0, 4], &[0, 0, 4]),
            (&[1, 0, 0, 3, 0], &[1, 0, 0, 3, 3, 0]),
            (
                &[0, 0, 1, 0, 0, 0, 0, 0, 3, 5],
                &[0, 0, 3, 1, 0, 0, 3, 0, 0, 3, 0, 3, 5],
            ),
        ];
        for (rbsp, escaped) in cases {
            assert_eq!(with_emulation_prevention(rbsp), escaped, "{rbsp:?}");
            assert_eq!(without_emulation_prevention(escaped), rbsp, "{escaped:?}");
        }
    }
}
