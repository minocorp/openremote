use std::sync::OnceLock;

use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

use crate::clock::ticks_to_us;

pub fn monotonic_us() -> u64 {
    let mut ticks = 0;
    if unsafe { QueryPerformanceCounter(&raw mut ticks) }.is_err() {
        return 0;
    }
    performance_ticks_to_us(ticks)
}

pub(crate) fn performance_ticks_to_us(ticks: i64) -> u64 {
    ticks_to_us(ticks, frequency())
}

fn frequency() -> i64 {
    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        unsafe { QueryPerformanceFrequency(&raw mut frequency) }.map_or(0, |()| frequency)
    })
}
