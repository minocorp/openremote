const MAX_CONCEALED: u32 = 5;

#[derive(Debug, Default)]
pub(crate) struct AudioOrder {
    next: Option<u32>,
}

impl AudioOrder {
    pub(crate) fn accept(&mut self, audio_seq: u32) -> Option<u32> {
        let missing = match self.next {
            None => 0,
            Some(next) => match audio_seq.wrapping_sub(next) {
                ahead if ahead >= u32::MAX / 2 => return None,
                ahead if ahead > MAX_CONCEALED => 0,
                ahead => ahead,
            },
        };
        self.next = Some(audio_seq.wrapping_add(1));
        Some(missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_in_order_play_without_concealment() {
        let mut order = AudioOrder::default();
        assert_eq!(order.accept(7), Some(0));
        assert_eq!(order.accept(8), Some(0));
    }

    #[test]
    fn a_short_gap_is_concealed_before_the_next_packet() {
        let mut order = AudioOrder::default();
        order.accept(1);
        assert_eq!(order.accept(4), Some(2));
    }

    #[test]
    fn late_and_repeated_packets_are_dropped() {
        let mut order = AudioOrder::default();
        order.accept(10);
        assert_eq!(order.accept(10), None);
        assert_eq!(order.accept(9), None);
        assert_eq!(order.accept(11), Some(0));
    }

    #[test]
    fn a_long_gap_restarts_without_filling_it() {
        let mut order = AudioOrder::default();
        order.accept(1);
        assert_eq!(order.accept(100), Some(0));
    }

    #[test]
    fn sequence_numbers_wrap() {
        let mut order = AudioOrder::default();
        order.accept(u32::MAX);
        assert_eq!(order.accept(0), Some(0));
    }
}
