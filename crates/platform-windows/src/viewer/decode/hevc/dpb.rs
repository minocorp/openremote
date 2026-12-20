use super::slice::{NalHeader, PictureHeader};
use crate::error::WindowsError;

const MAX_REFERENCES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reference {
    pub(crate) poc: i32,
    pub(crate) slot: usize,
    pub(crate) long_term: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReferenceSets {
    pub(crate) before: Vec<usize>,
    pub(crate) after: Vec<usize>,
    pub(crate) long_term: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Skip,
    Decode { poc: i32, sets: ReferenceSets },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Dpb {
    references: Vec<Reference>,
    prev_tid0_poc: i32,
    restart: bool,
    skip_rasl: bool,
}

impl Default for Dpb {
    fn default() -> Self {
        Self {
            references: Vec::new(),
            prev_tid0_poc: 0,
            restart: true,
            skip_rasl: false,
        }
    }
}

impl Dpb {
    pub(crate) fn references(&self) -> &[Reference] {
        &self.references
    }

    pub(crate) fn slots(&self) -> Vec<usize> {
        self.references.iter().map(|reference| reference.slot).collect()
    }

    pub(crate) fn restart(&mut self) {
        self.restart = true;
    }

    pub(crate) fn begin(
        &mut self,
        nal: NalHeader,
        picture: &PictureHeader,
        log2_max_poc_lsb: u32,
    ) -> Result<Step, WindowsError> {
        let irap = nal.is_irap();
        if !irap && self.restart {
            return Err(WindowsError::Bitstream);
        }
        let fresh = irap && (nal.is_idr() || nal.is_bla() || self.restart);
        if irap {
            self.skip_rasl = fresh;
            self.restart = false;
        }
        if nal.is_rasl() && self.skip_rasl {
            return Ok(Step::Skip);
        }
        let poc = self.picture_order_count(picture.poc_lsb, log2_max_poc_lsb, fresh)?;
        if nal.temporal_id == 0 && !nal.is_rasl() && !nal.is_radl() && !nal.is_sub_layer_non_reference() {
            self.prev_tid0_poc = poc;
        }
        if fresh {
            self.references.clear();
        }
        let sets = self.mark(picture, poc, log2_max_poc_lsb)?;
        Ok(Step::Decode { poc, sets })
    }

    pub(crate) fn finish(&mut self, poc: i32, slot: usize) -> Result<(), WindowsError> {
        if self.references.len() >= MAX_REFERENCES {
            return Err(WindowsError::Bitstream);
        }
        self.references.push(Reference {
            poc,
            slot,
            long_term: false,
        });
        Ok(())
    }

    fn picture_order_count(&self, lsb: u32, log2_max_poc_lsb: u32, fresh: bool) -> Result<i32, WindowsError> {
        let max_lsb = 1_i32 << log2_max_poc_lsb;
        let lsb = i32::try_from(lsb).map_err(|_| WindowsError::Bitstream)?;
        if fresh {
            return Ok(lsb);
        }
        let last_lsb = self.prev_tid0_poc.rem_euclid(max_lsb);
        let base_msb = self.prev_tid0_poc - last_lsb;
        let msb = if lsb < last_lsb && last_lsb - lsb >= max_lsb / 2 {
            base_msb + max_lsb
        } else if lsb > last_lsb && lsb - last_lsb > max_lsb / 2 {
            base_msb - max_lsb
        } else {
            base_msb
        };
        msb.checked_add(lsb).ok_or(WindowsError::Bitstream)
    }

    fn mark(
        &mut self,
        picture: &PictureHeader,
        poc: i32,
        log2_max_poc_lsb: u32,
    ) -> Result<ReferenceSets, WindowsError> {
        let mask = (1_i64 << log2_max_poc_lsb) - 1;
        let mut kept = vec![false; self.references.len()];
        let mut sets = ReferenceSets::default();
        for entry in &picture.long_term {
            let lsb = i64::from(entry.poc_lsb);
            let target = entry
                .msb_cycle
                .map(|cycle| i64::from(poc) - i64::from(cycle) * (mask + 1) - (i64::from(poc) & mask) + lsb);
            let found = self.references.iter().position(|reference| match target {
                Some(full) => i64::from(reference.poc) == full,
                None => i64::from(reference.poc) & mask == lsb,
            });
            if let Some(index) = found {
                kept[index] = true;
                self.references[index].long_term = true;
                if entry.used {
                    sets.long_term.push(self.references[index].slot);
                }
            } else if entry.used {
                return Err(WindowsError::Bitstream);
            }
        }
        let short_term = picture
            .short_term
            .negative
            .iter()
            .map(|delta| (delta, true))
            .chain(picture.short_term.positive.iter().map(|delta| (delta, false)));
        for (delta, before) in short_term {
            let target = i64::from(poc) + i64::from(delta.poc);
            let found = self
                .references
                .iter()
                .position(|reference| !reference.long_term && i64::from(reference.poc) == target);
            match found {
                Some(index) => {
                    kept[index] = true;
                    if delta.used {
                        let slot = self.references[index].slot;
                        if before {
                            sets.before.push(slot);
                        } else {
                            sets.after.push(slot);
                        }
                    }
                }
                None if delta.used => return Err(WindowsError::Bitstream),
                None => {}
            }
        }
        let mut flags = kept.into_iter();
        self.references.retain(|_| flags.next().unwrap_or(false));
        Ok(sets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::decode::hevc::{
        rps::{Delta, ShortTermRps},
        slice::LongTermEntry,
    };

    const IDR: NalHeader = NalHeader {
        kind: 19,
        temporal_id: 0,
    };
    const CRA: NalHeader = NalHeader {
        kind: 21,
        temporal_id: 0,
    };
    const TRAIL_R: NalHeader = NalHeader {
        kind: 1,
        temporal_id: 0,
    };
    const TRAIL_N: NalHeader = NalHeader {
        kind: 0,
        temporal_id: 0,
    };
    const RASL_N: NalHeader = NalHeader {
        kind: 8,
        temporal_id: 0,
    };

    fn previous(count: i32) -> PictureHeader {
        PictureHeader {
            short_term: ShortTermRps {
                negative: (1..=count)
                    .map(|distance| Delta {
                        poc: -distance,
                        used: true,
                    })
                    .collect(),
                positive: Vec::new(),
            },
            ..PictureHeader::default()
        }
    }

    fn with_lsb(lsb: u32, picture: PictureHeader) -> PictureHeader {
        PictureHeader {
            poc_lsb: lsb,
            ..picture
        }
    }

    fn decode(
        dpb: &mut Dpb,
        nal: NalHeader,
        picture: &PictureHeader,
        slot: usize,
    ) -> Result<Step, WindowsError> {
        let step = dpb.begin(nal, picture, 4)?;
        if let Step::Decode { poc, .. } = &step {
            dpb.finish(*poc, slot)?;
        }
        Ok(step)
    }

    #[test]
    fn decoding_must_start_at_a_random_access_point() {
        let mut dpb = Dpb::default();
        assert_eq!(
            dpb.begin(TRAIL_R, &with_lsb(1, previous(1)), 4),
            Err(WindowsError::Bitstream)
        );
        assert!(matches!(
            dpb.begin(IDR, &PictureHeader::default(), 4),
            Ok(Step::Decode { poc: 0, .. })
        ));
    }

    #[test]
    fn a_low_delay_chain_references_the_previous_picture_and_drops_older_ones() {
        let mut dpb = Dpb::default();
        decode(&mut dpb, IDR, &PictureHeader::default(), 0).unwrap();
        for (lsb, slot) in [(1, 1), (2, 2), (3, 0)] {
            let step = decode(&mut dpb, TRAIL_R, &with_lsb(lsb, previous(1)), slot).unwrap();
            let Step::Decode { poc, sets } = step else {
                panic!("expected a decodable picture")
            };
            assert_eq!(poc, i32::try_from(lsb).unwrap());
            assert_eq!(sets.before.len(), 1);
            assert!(sets.after.is_empty() && sets.long_term.is_empty());
        }
        assert_eq!(dpb.slots(), vec![2, 0]);
    }

    #[test]
    fn picture_order_counts_wrap_past_the_largest_lsb() {
        let mut dpb = Dpb::default();
        decode(&mut dpb, IDR, &PictureHeader::default(), 0).unwrap();
        let mut last = 0;
        for step in 1..40_usize {
            let lsb = u32::try_from(step % 16).unwrap();
            let decoded = decode(&mut dpb, TRAIL_R, &with_lsb(lsb, previous(1)), step % 2).unwrap();
            let Step::Decode { poc, .. } = decoded else {
                panic!()
            };
            assert_eq!(poc, last + 1);
            last = poc;
        }
    }

    #[test]
    fn sub_layer_non_reference_pictures_do_not_anchor_the_next_count() {
        let mut dpb = Dpb::default();
        decode(&mut dpb, IDR, &PictureHeader::default(), 0).unwrap();
        for lsb in [5, 10] {
            decode(&mut dpb, TRAIL_N, &with_lsb(lsb, previous(0)), 1).unwrap();
        }
        let step = dpb.begin(TRAIL_R, &with_lsb(14, previous(0)), 4).unwrap();
        assert!(matches!(step, Step::Decode { poc: -2, .. }), "{step:?}");
    }

    #[test]
    fn a_missing_reference_the_picture_uses_is_a_bitstream_error() {
        let mut dpb = Dpb::default();
        decode(&mut dpb, IDR, &PictureHeader::default(), 0).unwrap();
        assert_eq!(
            dpb.begin(TRAIL_R, &with_lsb(2, previous(1)), 4),
            Err(WindowsError::Bitstream)
        );
    }

    #[test]
    fn a_long_term_reference_survives_until_it_leaves_the_set() {
        let mut dpb = Dpb::default();
        decode(&mut dpb, IDR, &PictureHeader::default(), 0).unwrap();
        let keep_idr = |lsb: u32, chained: i32| PictureHeader {
            long_term: vec![LongTermEntry {
                poc_lsb: 0,
                used: chained == 0,
                msb_cycle: None,
            }],
            ..with_lsb(lsb, previous(chained))
        };
        decode(&mut dpb, TRAIL_R, &keep_idr(1, 0), 1).unwrap();
        assert!(dpb.references()[0].long_term);
        decode(&mut dpb, TRAIL_R, &keep_idr(2, 1), 2).unwrap();
        let recovery = PictureHeader {
            long_term: vec![LongTermEntry {
                poc_lsb: 0,
                used: true,
                msb_cycle: None,
            }],
            ..with_lsb(3, previous(0))
        };
        let step = dpb.begin(TRAIL_R, &recovery, 4).unwrap();
        let Step::Decode { sets, .. } = step else { panic!() };
        assert_eq!(sets.long_term, vec![0]);
        assert_eq!(dpb.slots(), vec![0]);
        dpb.finish(3, 1).unwrap();
        dpb.begin(TRAIL_R, &with_lsb(4, previous(1)), 4).unwrap();
        assert_eq!(dpb.slots(), vec![1]);
    }

    #[test]
    fn long_term_pictures_with_an_msb_cycle_match_the_full_count() {
        let mut dpb = Dpb::default();
        decode(&mut dpb, IDR, &PictureHeader::default(), 0).unwrap();
        let keep_idr = |lsb: u32| PictureHeader {
            long_term: vec![LongTermEntry {
                poc_lsb: 0,
                used: lsb == 1,
                msb_cycle: Some(0),
            }],
            ..with_lsb(lsb, previous(i32::from(lsb > 1)))
        };
        for (index, lsb) in (1..=15).enumerate() {
            decode(&mut dpb, TRAIL_R, &keep_idr(lsb), 1 + index % 2).unwrap();
        }
        let wrapped = PictureHeader {
            long_term: vec![LongTermEntry {
                poc_lsb: 0,
                used: true,
                msb_cycle: Some(1),
            }],
            ..with_lsb(0, previous(1))
        };
        let step = dpb.begin(TRAIL_R, &wrapped, 4).unwrap();
        let Step::Decode { poc, sets } = step else {
            panic!()
        };
        assert_eq!(poc, 16);
        assert_eq!(sets.long_term, vec![0]);
    }

    #[test]
    fn rasl_pictures_after_a_starting_cra_are_skipped() {
        let mut dpb = Dpb::default();
        decode(&mut dpb, CRA, &with_lsb(8, PictureHeader::default()), 0).unwrap();
        assert_eq!(dpb.begin(RASL_N, &with_lsb(6, previous(0)), 4), Ok(Step::Skip));
        let step = decode(&mut dpb, TRAIL_R, &with_lsb(9, previous(1)), 1).unwrap();
        assert!(matches!(step, Step::Decode { poc: 9, .. }));
    }

    #[test]
    fn an_end_of_sequence_makes_the_next_random_access_point_start_afresh() {
        let mut dpb = Dpb::default();
        decode(&mut dpb, IDR, &PictureHeader::default(), 0).unwrap();
        decode(&mut dpb, TRAIL_R, &with_lsb(1, previous(1)), 1).unwrap();
        dpb.restart();
        let step = decode(&mut dpb, CRA, &with_lsb(12, previous(0)), 2).unwrap();
        assert!(matches!(step, Step::Decode { poc: 12, .. }));
        assert_eq!(dpb.slots(), vec![2]);
    }
}
