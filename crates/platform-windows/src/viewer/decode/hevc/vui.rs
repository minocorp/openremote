use openremote_media::bitstream::BitReader;

const EXTENDED_SAR: u32 = 255;
const MAX_CPB_COUNT: u32 = 31;

pub(crate) fn skip_vui(bits: &mut BitReader, max_sub_layers_minus1: u32) -> Option<()> {
    if bits.flag()? && bits.bits(8)? == EXTENDED_SAR {
        bits.skip(32)?;
    }
    if bits.flag()? {
        bits.skip(1)?;
    }
    if bits.flag()? {
        bits.skip(4)?;
        if bits.flag()? {
            bits.skip(24)?;
        }
    }
    if bits.flag()? {
        bits.ue()?;
        bits.ue()?;
    }
    bits.skip(3)?;
    if bits.flag()? {
        for _ in 0..4 {
            bits.ue()?;
        }
    }
    if bits.flag()? {
        bits.skip(64)?;
        if bits.flag()? {
            bits.ue()?;
        }
        if bits.flag()? {
            skip_hrd(bits, max_sub_layers_minus1)?;
        }
    }
    if bits.flag()? {
        bits.skip(3)?;
        for _ in 0..5 {
            bits.ue()?;
        }
    }
    Some(())
}

fn skip_hrd(bits: &mut BitReader, max_sub_layers_minus1: u32) -> Option<()> {
    let nal = bits.flag()?;
    let vcl = bits.flag()?;
    let mut sub_picture = false;
    if nal || vcl {
        sub_picture = bits.flag()?;
        if sub_picture {
            bits.skip(19)?;
        }
        bits.skip(8)?;
        if sub_picture {
            bits.skip(4)?;
        }
        bits.skip(15)?;
    }
    for _ in 0..=max_sub_layers_minus1 {
        let fixed_general = bits.flag()?;
        let fixed_within = fixed_general || bits.flag()?;
        let low_delay = if fixed_within {
            bits.ue()?;
            false
        } else {
            bits.flag()?
        };
        let cpb_count = if low_delay {
            0
        } else {
            bits.ue().filter(|&count| count <= MAX_CPB_COUNT)?
        };
        for present in [nal, vcl] {
            if present {
                skip_sub_layer_hrd(bits, cpb_count, sub_picture)?;
            }
        }
    }
    Some(())
}

fn skip_sub_layer_hrd(bits: &mut BitReader, cpb_count_minus1: u32, sub_picture: bool) -> Option<()> {
    for _ in 0..=cpb_count_minus1 {
        bits.ue()?;
        bits.ue()?;
        if sub_picture {
            bits.ue()?;
            bits.ue()?;
        }
        bits.skip(1)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use openremote_media::bitstream::{BitWriter, with_emulation_prevention};

    use super::*;

    fn remaining_after_skip(max_sub_layers_minus1: u32, write: impl FnOnce(&mut BitWriter)) -> Option<u32> {
        let mut writer = BitWriter::default();
        write(&mut writer);
        writer.bits(0b1010_1010, 8);
        let payload = with_emulation_prevention(&writer.into_rbsp());
        let mut bits = BitReader::new(&payload);
        skip_vui(&mut bits, max_sub_layers_minus1)?;
        bits.bits(8)
    }

    #[test]
    fn an_empty_vui_is_ten_flags() {
        assert_eq!(
            remaining_after_skip(0, |writer| writer.bits(0, 10)),
            Some(0b1010_1010)
        );
    }

    #[test]
    fn colour_description_and_timing_without_hrd_are_skipped() {
        let skipped = remaining_after_skip(0, |writer| {
            writer.flag(true);
            writer.bits(EXTENDED_SAR, 8);
            writer.bits(1, 16);
            writer.bits(1, 16);
            writer.flag(false);
            writer.flag(true);
            writer.bits(5, 3);
            writer.flag(true);
            writer.flag(true);
            writer.bits(0x01_01_01, 24);
            writer.flag(true);
            writer.ue(0);
            writer.ue(0);
            writer.bits(0, 3);
            writer.flag(true);
            for _ in 0..4 {
                writer.ue(2);
            }
            writer.flag(true);
            writer.bits(1, 32);
            writer.bits(60, 32);
            writer.flag(true);
            writer.ue(0);
            writer.flag(false);
            writer.flag(true);
            writer.bits(0, 3);
            for _ in 0..5 {
                writer.ue(1);
            }
        });
        assert_eq!(skipped, Some(0b1010_1010));
    }

    #[test]
    fn hrd_parameters_for_every_sub_layer_are_skipped() {
        let skipped = remaining_after_skip(1, |writer| {
            writer.bits(0, 8);
            writer.flag(true);
            writer.bits(1, 32);
            writer.bits(60, 32);
            writer.flag(false);
            writer.flag(true);
            writer.flag(true);
            writer.flag(false);
            writer.flag(true);
            writer.bits(0, 19);
            writer.bits(0, 8);
            writer.bits(0, 4);
            writer.bits(0, 15);
            writer.flag(true);
            writer.ue(0);
            writer.ue(1);
            for _ in 0..2 {
                writer.ue(9);
                writer.ue(9);
                writer.ue(9);
                writer.ue(9);
                writer.flag(true);
            }
            writer.flag(false);
            writer.flag(false);
            writer.flag(true);
            for _ in 0..4 {
                writer.ue(0);
            }
            writer.flag(false);
            writer.flag(false);
        });
        assert_eq!(skipped, Some(0b1010_1010));
    }
}
