//! What the client measures of a stream's video, every half second (frame rate, bit rate, the delay from the server's
//! capture to the packet's arrival), as the Mac and the iPad do (`StreamRenderer.statsInterval`): the statistics overlay is
//! made of it (`HostConnection::video_stats`). The Windows client's decoder (`viewer/decoder.rs`) and Android use it.

use std::time::{Duration, Instant};

use crate::overlay::StreamStats;

/// How much video one measurement covers (`StreamRenderer.statsInterval`).
pub const INTERVAL: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct StatsMeter {
    stream_id: Option<u32>,
    started: Option<Instant>,
    frames: u32,
    bytes: usize,
    latency_sum: f64,
    latency_count: u32,
    pixel_width: i64,
    pixel_height: i64,
    /// Server clock minus the device's, in nanoseconds (None until the clocks are synchronised).
    clock_offset: Option<i64>,
}

impl StatsMeter {
    pub fn set_clock_offset(&mut self, offset: Option<i64>) {
        self.clock_offset = offset;
    }

    /// The size of the pictures being decoded, in pixels.
    pub fn set_pixel_size(&mut self, width: i64, height: i64) {
        self.pixel_width = width;
        self.pixel_height = height;
    }

    /// Counts a packet of `stream_id` that arrived at `arrived` (the device's clock, ns). Returns the measurement of the
    /// last interval once it is over.
    pub fn record(&mut self, stream_id: u32, bytes: usize, capture_time: u64, arrived: u64, now: Instant) -> Option<(u32, StreamStats)> {
        if self.stream_id != Some(stream_id) {
            self.restart(stream_id, now);
        }
        self.frames += 1;
        self.bytes += bytes;
        if let Some(offset) = self.clock_offset {
            self.latency_sum += (arrived as i64 - (capture_time as i64 - offset)) as f64 / 1e6;
            self.latency_count += 1;
        }
        let started = self.started.unwrap_or(now);
        let seconds = now.duration_since(started).as_secs_f64();
        if now.duration_since(started) < INTERVAL || seconds <= 0.0 {
            return None;
        }
        let stats = StreamStats {
            frames_per_second: f64::from(self.frames) / seconds,
            megabits_per_second: self.bytes as f64 * 8.0 / seconds / 1e6,
            latency_milliseconds: (self.latency_count > 0).then(|| self.latency_sum / f64::from(self.latency_count)),
            pixel_width: self.pixel_width,
            pixel_height: self.pixel_height,
        };
        self.restart(stream_id, now);
        Some((stream_id, stats))
    }

    fn restart(&mut self, stream_id: u32, now: Instant) {
        self.stream_id = Some(stream_id);
        self.started = Some(now);
        self.frames = 0;
        self.bytes = 0;
        self.latency_sum = 0.0;
        self.latency_count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_after_an_interval_with_rates_and_latency() {
        let mut meter = StatsMeter::default();
        meter.set_pixel_size(1920, 1080);
        meter.set_clock_offset(Some(1_000_000));
        let start = Instant::now();
        // The server's clock is 1 ms ahead; a packet captured at 5 ms (server) arrives at 14 ms (device): 10 ms.
        assert!(meter.record(7, 12_500, 5_000_000, 14_000_000, start).is_none());
        for step in 1..15 {
            assert!(meter.record(7, 12_500, 5_000_000, 14_000_000, start + Duration::from_millis(30 * step)).is_none());
        }
        let (id, stats) = meter.record(7, 12_500, 5_000_000, 14_000_000, start + INTERVAL).expect("reports");
        assert_eq!(id, 7);
        assert!((stats.frames_per_second - 32.0).abs() < 0.01);
        assert!((stats.megabits_per_second - 3.2).abs() < 0.01);
        assert!((stats.latency_milliseconds.expect("latency") - 10.0).abs() < 0.01);
        assert_eq!((stats.pixel_width, stats.pixel_height), (1920, 1080));
    }

    #[test]
    fn latency_is_unknown_until_the_clocks_are_synchronised() {
        let mut meter = StatsMeter::default();
        let start = Instant::now();
        meter.record(1, 100, 0, 0, start);
        let (_, stats) = meter.record(1, 100, 0, 0, start + INTERVAL).expect("reports");
        assert_eq!(stats.latency_milliseconds, None);
    }

    #[test]
    fn a_new_stream_starts_a_new_interval() {
        let mut meter = StatsMeter::default();
        let start = Instant::now();
        meter.record(1, 100, 0, 0, start);
        // The first packet of another stream, long after: nothing to report for it yet.
        assert!(meter.record(2, 100, 0, 0, start + Duration::from_secs(5)).is_none());
        let (id, stats) = meter.record(2, 100, 0, 0, start + Duration::from_secs(5) + INTERVAL).expect("reports");
        assert_eq!(id, 2);
        assert!((stats.frames_per_second - 4.0).abs() < 0.01);
    }
}
