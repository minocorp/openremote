pub(crate) fn ticks_to_us(ticks: i64, frequency: i64) -> u64 {
    let (Ok(ticks), Ok(frequency)) = (u128::try_from(ticks), u128::try_from(frequency)) else {
        return 0;
    };
    if frequency == 0 {
        return 0;
    }
    u64::try_from(ticks * 1_000_000 / frequency).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn performance_counter_ticks_convert_to_microseconds() {
        let cases = [
            (10_000_000, 10_000_000, 1_000_000),
            (15, 10_000_000, 1),
            (3_579_545, 3_579_545, 1_000_000),
            (i64::MAX, 10_000_000, 922_337_203_685_477_580),
            (-5, 10_000_000, 0),
            (5, 0, 0),
        ];
        for (ticks, frequency, us) in cases {
            assert_eq!(ticks_to_us(ticks, frequency), us, "{ticks} at {frequency} Hz");
        }
    }
}
