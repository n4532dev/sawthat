use std::sync::OnceLock;

use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub const SECOND: i64 = 10_000_000;

pub fn now() -> i64 {
    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut f = 0;
        unsafe { QueryPerformanceFrequency(&mut f).unwrap() };
        f
    });
    let mut count = 0;
    unsafe { QueryPerformanceCounter(&mut count).unwrap() };
    (count as i128 * SECOND as i128 / frequency as i128) as i64
}
