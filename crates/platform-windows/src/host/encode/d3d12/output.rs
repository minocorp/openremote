pub(crate) const METADATA_SIZE: usize = 72;
pub(crate) const SUBREGION_SIZE: usize = 24;
const ERROR_OFFSET: usize = 0;
const WRITTEN_OFFSET: usize = 56;
const COUNT_OFFSET: usize = 64;
const PADDING_OFFSET: usize = 8;
const WORD: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Subregion {
    pub(crate) size: u64,
    pub(crate) padding: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Metadata {
    pub(crate) error: u64,
    pub(crate) written: u64,
    pub(crate) subregions: Vec<Subregion>,
}

pub(crate) const fn metadata_size(subregions: usize) -> usize {
    METADATA_SIZE + subregions * SUBREGION_SIZE
}

pub(crate) fn metadata(bytes: &[u8]) -> Option<Metadata> {
    let count = usize::try_from(word(bytes, COUNT_OFFSET)?).ok()?;
    let subregions = (0..count)
        .map(|index| {
            let start = index.checked_mul(SUBREGION_SIZE)?.checked_add(METADATA_SIZE)?;
            Some(Subregion {
                size: word(bytes, start)?,
                padding: word(bytes, start.checked_add(PADDING_OFFSET)?)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Metadata {
        error: word(bytes, ERROR_OFFSET)?,
        written: word(bytes, WRITTEN_OFFSET)?,
        subregions,
    })
}

pub(crate) fn assemble(headers: &[u8], bitstream: &[u8], subregions: &[Subregion]) -> Option<Vec<u8>> {
    let mut frame = Vec::with_capacity(headers.len() + bitstream.len());
    frame.extend_from_slice(headers);
    let mut start = 0_u64;
    for subregion in subregions {
        let end = start.checked_add(subregion.size)?;
        let begin = usize::try_from(start.checked_add(subregion.padding)?).ok()?;
        frame.extend_from_slice(bitstream.get(begin..usize::try_from(end).ok()?)?);
        start = end;
    }
    Some(frame)
}

fn word(bytes: &[u8], offset: usize) -> Option<u64> {
    let chunk = bytes.get(offset..offset.checked_add(WORD)?)?;
    chunk.try_into().ok().map(u64::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(words: &[u64]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    #[test]
    fn resolved_metadata_reads_the_error_the_size_and_every_subregion() {
        let bytes = resolved(&[0, 30, 1, 2, 3, 4, 5, 1234, 2, 1000, 0, 40, 234, 2, 16]);
        assert_eq!(bytes.len(), metadata_size(2));
        assert_eq!(
            metadata(&bytes),
            Some(Metadata {
                error: 0,
                written: 1234,
                subregions: vec![
                    Subregion {
                        size: 1000,
                        padding: 0
                    },
                    Subregion {
                        size: 234,
                        padding: 2
                    },
                ],
            })
        );
    }

    #[test]
    fn metadata_that_claims_more_subregions_than_it_holds_is_rejected() {
        let bytes = resolved(&[4, 0, 0, 0, 0, 0, 0, 99, 2, 99, 0, 0]);
        assert_eq!(metadata(&bytes), None);
        assert_eq!(metadata(&bytes[..40]), None);
    }

    #[test]
    fn a_frame_is_the_headers_followed_by_each_subregion_without_its_padding() {
        let bitstream = [0, 0, 0, 1, 0x26, 9, 7, 7, 0, 0, 1, 0x02, 5];
        let subregions = [
            Subregion { size: 8, padding: 0 },
            Subregion { size: 5, padding: 0 },
        ];
        assert_eq!(
            assemble(&[0, 0, 0, 1, 0x40], &bitstream, &subregions),
            Some(vec![
                0, 0, 0, 1, 0x40, 0, 0, 0, 1, 0x26, 9, 7, 7, 0, 0, 1, 0x02, 5
            ])
        );
        let padded = [Subregion { size: 8, padding: 2 }];
        assert_eq!(
            assemble(&[], &bitstream, &padded),
            Some(vec![0, 1, 0x26, 9, 7, 7])
        );
    }

    #[test]
    fn subregions_past_the_end_of_the_bitstream_are_rejected() {
        assert_eq!(
            assemble(&[], &[0, 0, 1], &[Subregion { size: 4, padding: 0 }]),
            None
        );
        assert_eq!(
            assemble(&[], &[0, 0, 1], &[Subregion { size: 1, padding: 2 }]),
            None
        );
    }
}
