use openremote_media::bitstream::BitReader;

const MAX_PICTURES: u32 = 16;
const MAX_DISTANCE: u32 = 1 << 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Delta {
    pub(crate) poc: i32,
    pub(crate) used: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ShortTermRps {
    pub(crate) negative: Vec<Delta>,
    pub(crate) positive: Vec<Delta>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ParsedRps {
    pub(crate) rps: ShortTermRps,
    pub(crate) reference_deltas: u32,
}

#[derive(Debug, Clone, Copy)]
struct Flags {
    used: bool,
    keep: bool,
}

impl ShortTermRps {
    fn delta_count(&self) -> usize {
        self.negative.len() + self.positive.len()
    }
}

pub(crate) fn parse(
    bits: &mut BitReader,
    earlier: &[ShortTermRps],
    in_slice_header: bool,
) -> Option<ParsedRps> {
    let predicted = !earlier.is_empty() && bits.flag()?;
    if predicted {
        predict(bits, earlier, in_slice_header)
    } else {
        explicit(bits).map(|rps| ParsedRps {
            rps,
            reference_deltas: 0,
        })
    }
}

fn explicit(bits: &mut BitReader) -> Option<ShortTermRps> {
    let negative_count = bits.ue().filter(|&count| count <= MAX_PICTURES)?;
    let positive_count = bits.ue().filter(|&count| count <= MAX_PICTURES)?;
    let negative = deltas(bits, negative_count, -1)?;
    let positive = deltas(bits, positive_count, 1)?;
    Some(ShortTermRps { negative, positive })
}

fn deltas(bits: &mut BitReader, count: u32, sign: i32) -> Option<Vec<Delta>> {
    let mut poc = 0_i32;
    (0..count)
        .map(|_| {
            let step = distance(bits)?;
            poc += sign * step;
            Some(Delta {
                poc,
                used: bits.flag()?,
            })
        })
        .collect()
}

fn distance(bits: &mut BitReader) -> Option<i32> {
    let minus1 = bits.ue().filter(|&value| value < MAX_DISTANCE)?;
    i32::try_from(minus1 + 1).ok()
}

fn predict(bits: &mut BitReader, earlier: &[ShortTermRps], in_slice_header: bool) -> Option<ParsedRps> {
    let back = if in_slice_header {
        usize::try_from(bits.ue()?).ok()?.checked_add(1)?
    } else {
        1
    };
    let reference = earlier.get(earlier.len().checked_sub(back)?)?;
    let negative_sign = bits.flag()?;
    let magnitude = distance(bits)?;
    let delta_rps = if negative_sign { -magnitude } else { magnitude };
    let flags = (0..=reference.delta_count())
        .map(|_| {
            let used = bits.flag()?;
            let keep = used || bits.flag()?;
            Some(Flags { used, keep })
        })
        .collect::<Option<Vec<_>>>()?;
    let rps = derive(reference, delta_rps, &flags);
    if u32::try_from(rps.delta_count()).ok()? > MAX_PICTURES {
        return None;
    }
    Some(ParsedRps {
        rps,
        reference_deltas: u32::try_from(reference.delta_count()).ok()?,
    })
}

fn derive(reference: &ShortTermRps, delta_rps: i32, flags: &[Flags]) -> ShortTermRps {
    let negatives = reference.negative.len();
    let own = flags[reference.delta_count()];
    let shifted = |delta: &Delta, flag: Flags| (delta.poc + delta_rps, flag);
    let from_positive = reference
        .positive
        .iter()
        .enumerate()
        .map(|(index, delta)| shifted(delta, flags[negatives + index]));
    let from_negative = reference
        .negative
        .iter()
        .enumerate()
        .map(|(index, delta)| shifted(delta, flags[index]));
    let itself = std::iter::once((delta_rps, own));
    let keep = |&(poc, flag): &(i32, Flags), below: bool| flag.keep && if below { poc < 0 } else { poc > 0 };
    let to_delta = |(poc, flag): (i32, Flags)| Delta { poc, used: flag.used };
    let negative = from_positive
        .clone()
        .rev()
        .chain(itself.clone())
        .chain(from_negative.clone())
        .filter(|entry| keep(entry, true))
        .map(to_delta)
        .collect();
    let positive = from_negative
        .rev()
        .chain(itself)
        .chain(from_positive)
        .filter(|entry| keep(entry, false))
        .map(to_delta)
        .collect();
    ShortTermRps { negative, positive }
}

#[cfg(test)]
mod tests {
    use openremote_media::bitstream::{BitWriter, with_emulation_prevention};

    use super::*;

    fn delta(poc: i32, used: bool) -> Delta {
        Delta { poc, used }
    }

    fn read(
        earlier: &[ShortTermRps],
        in_slice_header: bool,
        write: impl FnOnce(&mut BitWriter),
    ) -> Option<ParsedRps> {
        let mut writer = BitWriter::default();
        write(&mut writer);
        writer.trailing_bits();
        let payload = with_emulation_prevention(&writer.into_rbsp());
        parse(&mut BitReader::new(&payload), earlier, in_slice_header)
    }

    #[test]
    fn explicit_sets_accumulate_distances_away_from_the_current_picture() {
        let parsed = read(&[], false, |writer| {
            writer.ue(2);
            writer.ue(1);
            writer.ue(0);
            writer.flag(true);
            writer.ue(2);
            writer.flag(false);
            writer.ue(1);
            writer.flag(true);
        })
        .unwrap();
        assert_eq!(parsed.rps.negative, vec![delta(-1, true), delta(-4, false)]);
        assert_eq!(parsed.rps.positive, vec![delta(2, true)]);
        assert_eq!(parsed.reference_deltas, 0);
    }

    #[test]
    fn a_low_delay_set_predicted_from_its_neighbour_shifts_every_picture() {
        let earlier = [ShortTermRps {
            negative: vec![delta(-1, true), delta(-2, true)],
            positive: vec![],
        }];
        let parsed = read(&earlier, false, |writer| {
            writer.flag(true);
            writer.flag(true);
            writer.ue(0);
            writer.flag(true);
            writer.flag(true);
            writer.flag(true);
        })
        .unwrap();
        assert_eq!(
            parsed.rps.negative,
            vec![delta(-1, true), delta(-2, true), delta(-3, true)]
        );
        assert_eq!(parsed.rps.positive, Vec::<Delta>::new());
        assert_eq!(parsed.reference_deltas, 2);
    }

    #[test]
    fn prediction_splits_pictures_around_the_current_one() {
        let earlier = [ShortTermRps {
            negative: vec![delta(-1, true)],
            positive: vec![delta(2, true), delta(4, false)],
        }];
        let parsed = read(&earlier, false, |writer| {
            writer.flag(true);
            writer.flag(true);
            writer.ue(2);
            for _ in 0..4 {
                writer.flag(true);
            }
        })
        .unwrap();
        assert_eq!(
            parsed.rps.negative,
            vec![delta(-1, true), delta(-3, true), delta(-4, true)]
        );
        assert_eq!(parsed.rps.positive, vec![delta(1, true)]);
    }

    #[test]
    fn pictures_without_use_delta_are_dropped() {
        let earlier = [ShortTermRps {
            negative: vec![delta(-1, true), delta(-2, true)],
            positive: vec![],
        }];
        let parsed = read(&earlier, false, |writer| {
            writer.flag(true);
            writer.flag(true);
            writer.ue(0);
            writer.flag(false);
            writer.flag(false);
            writer.flag(true);
            writer.flag(false);
            writer.flag(true);
        })
        .unwrap();
        assert_eq!(parsed.rps.negative, vec![delta(-1, false), delta(-3, true)]);
    }

    #[test]
    fn slice_headers_choose_how_far_back_to_predict_from() {
        let earlier = [
            ShortTermRps {
                negative: vec![delta(-1, true)],
                positive: vec![],
            },
            ShortTermRps {
                negative: vec![delta(-5, true), delta(-6, true), delta(-7, true)],
                positive: vec![],
            },
        ];
        let parsed = read(&earlier, true, |writer| {
            writer.flag(true);
            writer.ue(1);
            writer.flag(true);
            writer.ue(0);
            writer.flag(true);
            writer.flag(true);
        })
        .unwrap();
        assert_eq!(parsed.rps.negative, vec![delta(-1, true), delta(-2, true)]);
        assert_eq!(parsed.reference_deltas, 1);
    }

    #[test]
    fn oversized_or_unreachable_sets_are_rejected() {
        assert_eq!(read(&[], false, |writer| writer.ue(17)), None);
        let earlier = [ShortTermRps::default()];
        assert_eq!(
            read(&earlier, true, |writer| {
                writer.flag(true);
                writer.ue(1);
            }),
            None
        );
    }
}
