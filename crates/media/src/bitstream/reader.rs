#[derive(Debug, Clone)]
pub struct BitReader {
    rbsp: Vec<u8>,
    position: usize,
}

impl BitReader {
    pub fn new(payload: &[u8]) -> Self {
        Self {
            rbsp: without_emulation_prevention(payload),
            position: 0,
        }
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn bits_left(&self) -> usize {
        (self.rbsp.len() * 8).saturating_sub(self.position)
    }

    pub fn bit(&mut self) -> Option<u32> {
        let byte = self.rbsp.get(self.position / 8)?;
        let bit = (byte >> (7 - self.position % 8)) & 1;
        self.position += 1;
        Some(u32::from(bit))
    }

    pub fn flag(&mut self) -> Option<bool> {
        Some(self.bit()? == 1)
    }

    pub fn bits(&mut self, count: u32) -> Option<u32> {
        if count > 32 {
            return None;
        }
        (0..count).try_fold(0_u32, |value, _| Some((value << 1) | self.bit()?))
    }

    pub fn skip(&mut self, count: usize) -> Option<()> {
        let end = self.position.checked_add(count)?;
        (end <= self.rbsp.len() * 8).then(|| self.position = end)
    }

    pub fn ue(&mut self) -> Option<u32> {
        let mut leading_zeros = 0;
        while self.bit()? == 0 {
            leading_zeros += 1;
            if leading_zeros > 31 {
                return None;
            }
        }
        let suffix = self.bits(leading_zeros)?;
        ((1_u64 << leading_zeros) - 1 + u64::from(suffix)).try_into().ok()
    }

    pub fn se(&mut self) -> Option<i32> {
        let code = i64::from(self.ue()?);
        let magnitude = (code + 1) / 2;
        let value = if code % 2 == 1 { magnitude } else { -magnitude };
        value.try_into().ok()
    }

    pub fn more_rbsp_data(&self) -> bool {
        let Some(last) = self.rbsp.iter().rposition(|&byte| byte != 0) else {
            return false;
        };
        let stop_bit = last * 8 + 7 - self.rbsp[last].trailing_zeros() as usize;
        self.position < stop_bit
    }
}

pub(crate) fn without_emulation_prevention(payload: &[u8]) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(payload.len());
    let mut zeros = 0;
    for &byte in payload {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        rbsp.push(byte);
    }
    rbsp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_width_fields_are_read_most_significant_bit_first() {
        let mut reader = BitReader::new(&[0b1011_0010, 0xff]);
        assert_eq!(reader.bits(3), Some(0b101));
        assert_eq!(reader.flag(), Some(true));
        assert_eq!(reader.bits(4), Some(0b0010));
        assert_eq!(reader.bits(8), Some(0xff));
        assert_eq!(reader.bit(), None);
    }

    #[test]
    fn a_field_wider_than_thirty_two_bits_is_refused() {
        assert_eq!(BitReader::new(&[0xff; 8]).bits(33), None);
    }

    #[test]
    fn exp_golomb_codes_decode_to_their_table_values() {
        let cases: [(&[u8], u32, i32); 5] = [
            (&[0b1000_0000], 0, 0),
            (&[0b0100_0000], 1, 1),
            (&[0b0110_0000], 2, -1),
            (&[0b0010_0000], 3, 2),
            (&[0b0010_1000], 4, -2),
        ];
        for (bits, unsigned, signed) in cases {
            assert_eq!(BitReader::new(bits).ue(), Some(unsigned), "{bits:?}");
            assert_eq!(BitReader::new(bits).se(), Some(signed), "{bits:?}");
        }
    }

    #[test]
    fn consecutive_exp_golomb_codes_decode_in_order() {
        let mut reader = BitReader::new(&[0b1010_0110, 0b0011_1000]);
        assert_eq!(reader.ue(), Some(0));
        assert_eq!(reader.ue(), Some(1));
        assert_eq!(reader.ue(), Some(2));
        assert_eq!(reader.ue(), Some(13));
    }

    #[test]
    fn an_endless_run_of_zeros_is_not_a_code() {
        assert_eq!(BitReader::new(&[0; 8]).ue(), None);
    }

    #[test]
    fn emulation_prevention_bytes_are_removed_before_reading() {
        assert_eq!(
            without_emulation_prevention(&[0, 0, 3, 1, 0, 0, 3, 0, 0, 3]),
            vec![0, 0, 1, 0, 0, 0, 0]
        );
    }

    #[test]
    fn reading_past_the_end_fails() {
        let mut reader = BitReader::new(&[0xff]);
        assert_eq!(reader.bits(8), Some(0xff));
        assert_eq!(reader.bits(1), None);
        assert_eq!(reader.skip(1), None);
    }

    #[test]
    fn skipping_past_the_end_fails_and_keeps_the_position() {
        let mut reader = BitReader::new(&[0xaa]);
        assert_eq!(reader.skip(9), None);
        assert_eq!(reader.position(), 0);
        assert_eq!(reader.skip(8), Some(()));
        assert_eq!(reader.bits_left(), 0);
    }

    #[test]
    fn rbsp_data_ends_before_the_stop_bit() {
        let mut reader = BitReader::new(&[0b1010_1000]);
        assert!(reader.more_rbsp_data());
        reader.skip(3);
        assert!(reader.more_rbsp_data());
        reader.skip(1);
        assert!(!reader.more_rbsp_data());
        assert!(!BitReader::new(&[0, 0]).more_rbsp_data());
    }
}
