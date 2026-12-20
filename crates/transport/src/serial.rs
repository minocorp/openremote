pub(crate) const fn epoch_is_newer(candidate: u16, current: u16) -> bool {
    let ahead = candidate.wrapping_sub(current);
    ahead != 0 && ahead < 0x8000
}

pub(crate) const fn tseq_ahead(from: u32, to: u32) -> Option<u32> {
    let ahead = to.wrapping_sub(from);
    if ahead < 0x8000_0000 { Some(ahead) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epochs_compare_across_the_wrap() {
        let cases = [
            (1, 0, true),
            (0, 1, false),
            (0, 0xffff, true),
            (0xffff, 0, false),
            (5, 5, false),
            (0x8000, 0, false),
        ];
        for (candidate, current, newer) in cases {
            assert_eq!(
                epoch_is_newer(candidate, current),
                newer,
                "{candidate} vs {current}"
            );
        }
    }

    #[test]
    fn tseq_distance_is_forward_only() {
        assert_eq!(tseq_ahead(10, 13), Some(3));
        assert_eq!(tseq_ahead(u32::MAX, 1), Some(2));
        assert_eq!(tseq_ahead(13, 10), None);
        assert_eq!(tseq_ahead(7, 7), Some(0));
    }
}
