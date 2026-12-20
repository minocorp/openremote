use openremote_media::bitstream::BitReader;

const FLAT: u8 = 16;
const SIZES: usize = 4;
const MATRICES: usize = 6;
const COEFFICIENTS: usize = 64;

const DEFAULT_INTRA: [u8; COEFFICIENTS] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 16, 17, 16, 17, 18, 17, 18, 18, 17, 18, 21, 19, 20, 21, 20,
    19, 21, 24, 22, 22, 24, 24, 22, 22, 24, 25, 25, 27, 30, 27, 25, 25, 29, 31, 35, 35, 31, 29, 36, 41, 44,
    41, 36, 47, 54, 54, 47, 65, 70, 65, 88, 88, 115,
];

const DEFAULT_INTER: [u8; COEFFICIENTS] = [
    16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 17, 17, 17, 17, 17, 18, 18, 18, 18, 18, 18, 20, 20, 20, 20, 20,
    20, 20, 24, 24, 24, 24, 24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 28, 28, 28, 28, 28, 28, 33, 33, 33,
    33, 33, 41, 41, 41, 41, 54, 54, 54, 71, 71, 91,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScalingLists {
    pub(crate) lists: [[[u8; COEFFICIENTS]; MATRICES]; SIZES],
    pub(crate) dc: [[u8; MATRICES]; 2],
}

impl Default for ScalingLists {
    fn default() -> Self {
        let mut lists = Self {
            lists: [[[FLAT; COEFFICIENTS]; MATRICES]; SIZES],
            dc: [[FLAT; MATRICES]; 2],
        };
        for matrices in lists.lists.iter_mut().skip(1) {
            for (matrix, list) in matrices.iter_mut().enumerate() {
                *list = default_list(matrix);
            }
        }
        lists
    }
}

impl ScalingLists {
    pub(crate) fn parse(bits: &mut BitReader) -> Option<Self> {
        let mut lists = Self::default();
        for size in 0..SIZES {
            let step = if size == 3 { 3 } else { 1 };
            for matrix in (0..MATRICES).step_by(step) {
                if bits.flag()? {
                    lists.read(bits, size, matrix)?;
                } else {
                    let delta = usize::try_from(bits.ue()?).ok()?;
                    lists.predict(size, matrix, matrix.checked_sub(delta.checked_mul(step)?)?);
                }
            }
        }
        Some(lists)
    }

    fn predict(&mut self, size: usize, matrix: usize, reference: usize) {
        if reference == matrix {
            self.lists[size][matrix] = if size == 0 {
                [FLAT; COEFFICIENTS]
            } else {
                default_list(matrix)
            };
            if size > 1 {
                self.dc[size - 2][matrix] = FLAT;
            }
        } else {
            self.lists[size][matrix] = self.lists[size][reference];
            if size > 1 {
                self.dc[size - 2][matrix] = self.dc[size - 2][reference];
            }
        }
    }

    fn read(&mut self, bits: &mut BitReader, size: usize, matrix: usize) -> Option<()> {
        let count = if size == 0 { 16 } else { COEFFICIENTS };
        let mut next = 8_i32;
        if size > 1 {
            next = bits.se()?.checked_add(8).filter(|dc| (1..=255).contains(dc))?;
            self.dc[size - 2][matrix] = u8::try_from(next).ok()?;
        }
        for coefficient in self.lists[size][matrix].iter_mut().take(count) {
            let delta = bits.se().filter(|delta| (-128..=127).contains(delta))?;
            next = (next + delta + 256) % 256;
            *coefficient = u8::try_from(next).ok()?;
        }
        Some(())
    }
}

fn default_list(matrix: usize) -> [u8; COEFFICIENTS] {
    if matrix < 3 { DEFAULT_INTRA } else { DEFAULT_INTER }
}

#[cfg(test)]
mod tests {
    use openremote_media::bitstream::{BitWriter, with_emulation_prevention};

    use super::*;

    fn parse(write: impl FnOnce(&mut BitWriter)) -> Option<ScalingLists> {
        let mut writer = BitWriter::default();
        write(&mut writer);
        writer.trailing_bits();
        ScalingLists::parse(&mut BitReader::new(&with_emulation_prevention(
            &writer.into_rbsp(),
        )))
    }

    fn predict_all_from_defaults(writer: &mut BitWriter, skip: usize) {
        for _ in skip..20 {
            writer.flag(false);
            writer.ue(0);
        }
    }

    #[test]
    fn defaults_are_flat_for_4x4_and_the_standard_tables_above() {
        let lists = ScalingLists::default();
        assert_eq!(lists.lists[0][4][..16], [16; 16]);
        assert_eq!(lists.lists[1][0], DEFAULT_INTRA);
        assert_eq!(lists.lists[2][5], DEFAULT_INTER);
        assert_eq!(lists.lists[3][3], DEFAULT_INTER);
        assert_eq!(lists.dc, [[16; 6]; 2]);
    }

    #[test]
    fn predicting_every_list_from_its_default_reproduces_the_defaults() {
        assert_eq!(
            parse(|writer| predict_all_from_defaults(writer, 0)),
            Some(ScalingLists::default())
        );
    }

    #[test]
    fn explicit_coefficients_accumulate_deltas_modulo_256() {
        let lists = parse(|writer| {
            writer.flag(true);
            writer.se(4);
            for _ in 1..16 {
                writer.se(1);
            }
            predict_all_from_defaults(writer, 1);
        })
        .unwrap();
        let expected: Vec<u8> = (12..28).collect();
        assert_eq!(lists.lists[0][0][..16], expected[..]);
    }

    #[test]
    fn large_lists_carry_their_own_dc_coefficient() {
        let lists = parse(|writer| {
            predict_all_from_defaults(writer, 8);
            writer.flag(true);
            writer.se(2);
            for _ in 0..64 {
                writer.se(0);
            }
            predict_all_from_defaults(writer, 13);
        })
        .unwrap();
        assert_eq!(lists.dc[0][0], 10);
        assert_eq!(lists.lists[2][0], [10; 64]);
    }

    #[test]
    fn a_list_copied_from_an_earlier_matrix_takes_its_dc_too() {
        let lists = parse(|writer| {
            predict_all_from_defaults(writer, 8);
            writer.flag(true);
            writer.se(-3);
            for _ in 0..64 {
                writer.se(0);
            }
            writer.flag(false);
            writer.ue(1);
            predict_all_from_defaults(writer, 14);
        })
        .unwrap();
        assert_eq!(lists.dc[0][1], 5);
        assert_eq!(lists.lists[2][1], [5; 64]);
    }

    #[test]
    fn large_list_predictions_step_over_the_chroma_matrices() {
        let lists = parse(|writer| {
            predict_all_from_defaults(writer, 2);
            writer.flag(true);
            writer.se(0);
            for _ in 0..64 {
                writer.se(0);
            }
            writer.flag(false);
            writer.ue(1);
        })
        .unwrap();
        assert_eq!(lists.lists[3][3], [8; 64]);
        assert_eq!(lists.dc[1][3], 8);
    }

    #[test]
    fn predictions_from_before_the_first_matrix_are_rejected() {
        assert_eq!(
            parse(|writer| {
                writer.flag(false);
                writer.ue(1);
            }),
            None
        );
    }
}
