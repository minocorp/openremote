pub(crate) const ABGR8888: u32 = u32::from_le_bytes(*b"AB24");

pub(crate) fn shared_modifiers(renderable: &[u64], display_formats: &[(u32, u64)]) -> Vec<u64> {
    renderable
        .iter()
        .copied()
        .filter(|modifier| display_formats.contains(&(ABGR8888, *modifier)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINEAR: u64 = 0;
    const TILED: u64 = 0x0100_0000_0000_0001;

    #[test]
    fn only_modifiers_both_sides_know_for_this_format_are_kept() {
        let display = [
            (ABGR8888, TILED),
            (ABGR8888, LINEAR),
            (u32::from_le_bytes(*b"XR24"), 7),
        ];
        assert_eq!(
            shared_modifiers(&[TILED, 5, LINEAR], &display),
            vec![TILED, LINEAR]
        );
    }

    #[test]
    fn a_display_without_dmabuf_support_shares_nothing() {
        assert_eq!(shared_modifiers(&[TILED, LINEAR], &[]), Vec::<u64>::new());
    }

    #[test]
    fn modifiers_of_another_format_do_not_count() {
        let display = [(u32::from_le_bytes(*b"XR24"), TILED)];
        assert_eq!(shared_modifiers(&[TILED], &display), Vec::<u64>::new());
    }

    #[test]
    fn the_fourcc_spells_abgr_as_the_kernel_does() {
        assert_eq!(ABGR8888, 0x3432_4241);
    }
}
