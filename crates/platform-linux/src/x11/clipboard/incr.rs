const MIN_CHUNK: usize = 4096;

pub(super) fn chunk_size(maximum_request_bytes: usize) -> usize {
    (maximum_request_bytes / 4).max(MIN_CHUNK)
}

#[derive(Debug)]
pub(super) struct Outgoing {
    data: Vec<u8>,
    offset: usize,
    chunk: usize,
    finished: bool,
}

impl Outgoing {
    pub(super) fn new(data: Vec<u8>, chunk: usize) -> Self {
        Self {
            data,
            offset: 0,
            chunk: chunk.max(1),
            finished: false,
        }
    }

    pub(super) fn next_chunk(&mut self) -> Option<&[u8]> {
        if self.finished {
            return None;
        }
        let end = (self.offset + self.chunk).min(self.data.len());
        let chunk = &self.data[self.offset..end];
        self.finished = chunk.is_empty();
        self.offset = end;
        Some(chunk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_chunks(mut outgoing: Outgoing) -> Vec<Vec<u8>> {
        std::iter::from_fn(|| outgoing.next_chunk().map(<[u8]>::to_vec)).collect()
    }

    #[test]
    fn data_is_cut_into_chunks_and_ends_with_an_empty_one() {
        assert_eq!(
            all_chunks(Outgoing::new(vec![1, 2, 3, 4, 5], 2)),
            [vec![1, 2], vec![3, 4], vec![5], vec![]]
        );
        assert_eq!(all_chunks(Outgoing::new(vec![1, 2], 2)), [vec![1, 2], vec![]]);
    }

    #[test]
    fn empty_data_is_only_the_terminator() {
        assert_eq!(all_chunks(Outgoing::new(Vec::new(), 8)), [Vec::<u8>::new()]);
    }

    #[test]
    fn a_zero_chunk_size_still_makes_progress() {
        assert_eq!(
            all_chunks(Outgoing::new(vec![7, 8], 0)),
            [vec![7], vec![8], vec![]]
        );
    }

    #[test]
    fn a_quarter_of_the_request_limit_is_used_per_chunk() {
        assert_eq!(chunk_size(262_144), 65_536);
        assert_eq!(chunk_size(16_384_000), 4_096_000);
        assert_eq!(chunk_size(100), 4096);
    }
}
