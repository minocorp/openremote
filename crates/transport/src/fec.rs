use std::collections::BTreeMap;

use bytes::Bytes;

pub(crate) fn parity_count(data_count: usize) -> usize {
    data_count.div_ceil(10).max(1)
}

pub(crate) fn shard_len(longest: usize) -> usize {
    longest.max(1).next_multiple_of(2)
}

pub(crate) fn encode(payloads: &[Bytes]) -> Option<Vec<Bytes>> {
    let shard = shard_len(payloads.iter().map(Bytes::len).max()?);
    let padded = payloads.iter().map(|payload| padded(payload, shard));
    let parity = reed_solomon_simd::encode(payloads.len(), parity_count(payloads.len()), padded).ok()?;
    Some(parity.into_iter().map(Bytes::from).collect())
}

pub(crate) fn recover<'a>(
    data_count: usize,
    shard: usize,
    data: impl Iterator<Item = (usize, &'a Bytes)>,
    parity: impl Iterator<Item = (usize, &'a Bytes)>,
) -> Option<BTreeMap<usize, Vec<u8>>> {
    let data = data.map(|(index, payload)| (index, padded(payload, shard)));
    reed_solomon_simd::decode(data_count, parity_count(data_count), data, parity).ok()
}

fn padded(payload: &[u8], len: usize) -> Vec<u8> {
    let mut shard = Vec::with_capacity(len);
    shard.extend_from_slice(payload);
    shard.resize(len, 0);
    shard
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parity_is_a_tenth_of_the_data_rounded_up_with_at_least_one() {
        let cases = [(1, 1), (9, 1), (10, 1), (11, 2), (20, 2), (21, 3), (320, 32)];
        for (data, parity) in cases {
            assert_eq!(parity_count(data), parity, "{data} data shards");
        }
    }

    #[test]
    fn shards_are_even_and_never_empty() {
        assert_eq!(shard_len(0), 2);
        assert_eq!(shard_len(1), 2);
        assert_eq!(shard_len(1162), 1162);
        assert_eq!(shard_len(1163), 1164);
    }

    #[test]
    fn any_missing_shards_up_to_the_parity_count_are_recovered() {
        let payloads: Vec<Bytes> = (0..12_u8)
            .map(|i| Bytes::from(vec![i; if i == 11 { 7 } else { 40 }]))
            .collect();
        let parity = encode(&payloads).unwrap();
        assert_eq!(parity.len(), 2);
        let survivors = payloads
            .iter()
            .enumerate()
            .filter(|(index, _)| ![3, 11].contains(index));
        let restored = recover(12, 40, survivors, parity.iter().enumerate()).unwrap();
        assert_eq!(restored[&3], vec![3; 40]);
        let mut last = vec![11; 7];
        last.resize(40, 0);
        assert_eq!(restored[&11], last);
    }

    #[test]
    fn too_many_missing_shards_cannot_be_recovered() {
        let payloads: Vec<Bytes> = (0..5_u8).map(|i| Bytes::from(vec![i; 10])).collect();
        let parity = encode(&payloads).unwrap();
        let survivors = payloads.iter().enumerate().skip(2);
        assert!(recover(5, 10, survivors, parity.iter().enumerate()).is_none());
    }
}
