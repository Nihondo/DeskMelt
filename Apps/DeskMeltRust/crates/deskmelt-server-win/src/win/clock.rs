//! The server's clock: QueryPerformanceCounter in nanoseconds. Windows.Graphics.Capture stamps frames in QPC time
//! (`SystemRelativeTime`), so frame times and `pong.server_time` share it, as `HostClock` and ScreenCaptureKit do on
//! the Mac.

use std::sync::OnceLock;

use windows::Foundation::TimeSpan;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

fn frequency() -> i64 {
    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // Cannot fail on Windows XP and later.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        frequency.max(1)
    })
}

pub fn now_ns() -> u64 {
    let mut ticks = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut ticks) };
    (i128::from(ticks) * 1_000_000_000 / i128::from(frequency())) as u64
}

/// A WinRT `TimeSpan` in QPC time (100 ns units), such as a capture frame's `SystemRelativeTime`.
pub fn time_span_ns(span: TimeSpan) -> u64 {
    span.Duration.max(0) as u64 * 100
}
