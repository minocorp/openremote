use openremote_media::bitstream::BitReader;

const FLAT: u8 = 16;

const DEFAULT_4X4_INTRA: [u8; 16] = [6, 13, 13, 20, 20, 20, 28, 28, 28, 28, 32, 32, 32, 37, 37, 42];
const DEFAULT_4X4_INTER: [u8; 16] = [10, 14, 14, 20, 20, 20, 24, 24, 24, 24, 27, 27, 27, 30, 30, 34];
const DEFAULT_8X8_INTRA: [u8; 64] = [
    6, 10, 10, 13, 11, 13, 16, 16, 16, 16, 18, 18, 18, 18, 18, 23, 23, 23, 23, 23, 23, 25, 25, 25, 25, 25,
    25, 25, 27, 27, 27, 27, 27, 27, 27, 27, 29, 29, 29, 29, 29, 29, 29, 31, 31, 31, 31, 31, 31, 33, 33, 33,
    33, 33, 36, 36, 36, 36, 38, 38, 38, 40, 40, 42,
];
const DEFAULT_8X8_INTER: [u8; 64] = [
    9, 13, 13, 15, 13, 15, 17, 17, 17, 17, 19, 19, 19, 19, 19, 21, 21, 21, 21, 21, 21, 22, 22, 22, 22, 22,
    22, 22, 24, 24, 24, 24, 24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 27, 27, 27, 27, 27, 27, 28, 28, 28,
    28, 28, 30, 30, 30, 30, 32, 32, 32, 33, 33, 35,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScalingMatrix {
    pub(crate) lists4x4: [[u8; 16]; 6],
    pub(crate) lists8x8: [[u8; 64]; 6],
}

enum Coded<const N: usize> {
    Absent,
    Default,
    Explicit([u8; N]),
}

impl ScalingMatrix {
    pub(crate) fn flat() -> Self {
        Self {
            lists4x4: [[FLAT; 16]; 6],
            lists8x8: [[FLAT; 64]; 6],
        }
    }

    pub(crate) fn parse(bits: &mut BitReader, count: usize, sequence: Option<&Self>) -> Option<Self> {
        let mut matrix = Self::flat();
        for index in 0..6 {
            let coded = if index < count { read(bits)? } else { Coded::Absent };
            matrix.lists4x4[index] = match coded {
                Coded::Explicit(list) => list,
                Coded::Default => default_4x4(index),
                Coded::Absent => match index {
                    0 | 3 => sequence.map_or(default_4x4(index), |sequence| sequence.lists4x4[index]),
                    _ => matrix.lists4x4[index - 1],
                },
            };
        }
        for index in 0..6 {
            let coded = if index + 6 < count {
                read(bits)?
            } else {
                Coded::Absent
            };
            matrix.lists8x8[index] = match coded {
                Coded::Explicit(list) => list,
                Coded::Default => default_8x8(index),
                Coded::Absent => match index {
                    0 | 1 => sequence.map_or(default_8x8(index), |sequence| sequence.lists8x8[index]),
                    _ => matrix.lists8x8[index - 2],
                },
            };
        }
        Some(matrix)
    }
}

fn default_4x4(index: usize) -> [u8; 16] {
    if index < 3 {
        DEFAULT_4X4_INTRA
    } else {
        DEFAULT_4X4_INTER
    }
}

fn default_8x8(index: usize) -> [u8; 64] {
    if index.is_multiple_of(2) {
        DEFAULT_8X8_INTRA
    } else {
        DEFAULT_8X8_INTER
    }
}

fn read<const N: usize>(bits: &mut BitReader) -> Option<Coded<N>> {
    if !bits.flag()? {
        return Some(Coded::Absent);
    }
    let mut list = [0_u8; N];
    let mut previous = 8_i32;
    let mut next = 8_i32;
    for (position, value) in list.iter_mut().enumerate() {
        if next != 0 {
            let delta = bits.se().filter(|delta| (-128..=127).contains(delta))?;
            next = (previous + delta + 256) % 256;
            if position == 0 && next == 0 {
                return Some(Coded::Default);
            }
        }
        let chosen = if next == 0 { previous } else { next };
        *value = u8::try_from(chosen).ok()?;
        previous = chosen;
    }
    Some(Coded::Explicit(list))
}

#[cfg(test)]
mod tests {
    use openremote_media::bitstream::{BitWriter, with_emulation_prevention};

    use super::*;

    fn parse(
        count: usize,
        sequence: Option<&ScalingMatrix>,
        write: impl FnOnce(&mut BitWriter),
    ) -> ScalingMatrix {
        let mut writer = BitWriter::default();
        write(&mut writer);
        writer.trailing_bits();
        let payload = with_emulation_prevention(&writer.into_rbsp());
        ScalingMatrix::parse(&mut BitReader::new(&payload), count, sequence).unwrap()
    }

    #[test]
    fn absent_lists_fall_back_to_the_defaults_in_a_sequence_set() {
        let matrix = parse(8, None, |writer| writer.bits(0, 8));
        assert_eq!(
            matrix.lists4x4,
            [
                DEFAULT_4X4_INTRA,
                DEFAULT_4X4_INTRA,
                DEFAULT_4X4_INTRA,
                DEFAULT_4X4_INTER,
                DEFAULT_4X4_INTER,
                DEFAULT_4X4_INTER
            ]
        );
        assert_eq!(matrix.lists8x8[0], DEFAULT_8X8_INTRA);
        assert_eq!(matrix.lists8x8[1], DEFAULT_8X8_INTER);
    }

    #[test]
    fn a_zero_first_delta_selects_the_default_list() {
        let matrix = parse(6, None, |writer| {
            writer.flag(true);
            writer.se(-8);
            writer.bits(0, 5);
        });
        assert_eq!(matrix.lists4x4[0], DEFAULT_4X4_INTRA);
    }

    #[test]
    fn a_zero_later_delta_repeats_the_last_value_to_the_end() {
        let matrix = parse(6, None, |writer| {
            writer.flag(true);
            writer.se(2);
            writer.se(3);
            writer.se(-13);
            writer.bits(0, 5);
        });
        let mut expected = [13_u8; 16];
        expected[0] = 10;
        assert_eq!(matrix.lists4x4[0], expected);
        assert_eq!(matrix.lists4x4[1], expected);
        assert_eq!(matrix.lists4x4[2], expected);
        assert_eq!(matrix.lists4x4[3], DEFAULT_4X4_INTER);
    }

    #[test]
    fn picture_sets_fall_back_to_the_sequence_lists() {
        let mut sequence = ScalingMatrix::flat();
        sequence.lists4x4[0] = [5; 16];
        sequence.lists4x4[3] = [7; 16];
        sequence.lists8x8[1] = [9; 64];
        let matrix = parse(8, Some(&sequence), |writer| writer.bits(0, 8));
        assert_eq!(matrix.lists4x4[2], [5; 16]);
        assert_eq!(matrix.lists4x4[5], [7; 16]);
        assert_eq!(matrix.lists8x8[1], [9; 64]);
        assert_eq!(matrix.lists8x8[0], [FLAT; 64]);
    }

    #[test]
    fn explicit_8x8_lists_are_read_after_the_six_4x4_lists() {
        let matrix = parse(8, None, |writer| {
            writer.bits(0, 6);
            writer.flag(true);
            writer.se(4);
            for _ in 1..64 {
                writer.se(0);
            }
            writer.flag(false);
        });
        assert_eq!(matrix.lists8x8[0], [12; 64]);
        assert_eq!(matrix.lists8x8[1], DEFAULT_8X8_INTER);
    }
}
