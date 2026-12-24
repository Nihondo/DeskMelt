//! `DMVideo/BitrateController.swift`: flow control from frame acknowledgements, and the encoder's bit rate.

use std::collections::HashMap;

use dm_protocol::{StreamPriority, VideoCodec};

/// `VideoEncoder.Configuration.recommendedBitRate`: bits per pixel per frame from the Phase 0 measurements
/// (about 20 Mbps for HEVC at 3200x2000@60), between 4 and 40 Mbps.
pub fn recommended_bit_rate(codec: VideoCodec, width: u32, height: u32, frame_rate: u32) -> i64 {
    let bits_per_pixel = if codec == VideoCodec::Hevc { 0.06 } else { 0.1 };
    let rate = f64::from(width) * f64::from(height) * f64::from(frame_rate) * bits_per_pixel;
    rate.clamp(4_000_000.0, 40_000_000.0) as i64
}

// parity: P-bitrate
/// Adapts the encoder's bit rate to the network. The part of a frame's round trip above the smallest recent one is time
/// spent waiting in queues; when that grows, the bit rate drops, and when it stays small, the bit rate climbs back.
/// An interval between the two thresholds neither counts towards a step up nor undoes the clear ones before it: bursty
/// content on a slow path (a changed screen every few seconds) gives such intervals now and then, and resetting on them
/// held the bit rate below its ceiling for good (W-23).
#[derive(Clone, Debug, PartialEq)]
pub struct BitrateController {
    bit_rate: i64,
    maximum_bit_rate: i64,
    clear_intervals: u32,
}

impl BitrateController {
    pub(crate) const CONGESTED_MILLISECONDS: f64 = 40.0;
    const CLEAR_MILLISECONDS: f64 = 10.0;
    const DECREASE_FACTOR: f64 = 0.7;
    const INCREASE_FACTOR: f64 = 1.15;
    /// Below `MINIMUM_BIT_RATE` (only reached on a path slower than 1 Mbps) the rate climbs back faster: at 250 kbps the
    /// encoder dropped most frames of a busy window (2 or 3 a second in a macOS VM), and steps of 1.15 took 30 s to get back
    /// to 1 Mbps after the path was free again (M-09).
    const INCREASE_FACTOR_BELOW_MINIMUM: f64 = 1.5;
    const CLEAR_INTERVALS_BEFORE_INCREASE: u32 = 3;
    pub const MINIMUM_BIT_RATE: i64 = 1_000_000;
    /// The lowest the rate drops under congestion. Below `MINIMUM_BIT_RATE`: on a path slower than 1 Mbps a floor of
    /// 1 Mbps still sent more than the path carried, and the delay grew to 8 s at 96 KiB/s (M-09).
    pub const FLOOR_BIT_RATE: i64 = 250_000;

    /// The ceiling for a stream: the rate recommended for its resolution, halved for low quality.
    pub fn maximum(recommended: i64, priority: StreamPriority) -> i64 {
        if priority == StreamPriority::LowQuality { Self::MINIMUM_BIT_RATE.max(recommended / 2) } else { recommended }
    }

    pub fn new(maximum_bit_rate: i64) -> Self {
        Self { bit_rate: maximum_bit_rate, maximum_bit_rate, clear_intervals: 0 }
    }

    pub fn bit_rate(&self) -> i64 {
        self.bit_rate
    }

    pub fn maximum_bit_rate(&self) -> i64 {
        self.maximum_bit_rate
    }

    /// A new resolution changes the ceiling; the current rate is kept unless it is above it.
    pub fn set_maximum(&mut self, maximum: i64) {
        self.maximum_bit_rate = maximum;
        self.bit_rate = self.bit_rate.min(maximum);
    }

    /// Feeds one interval's queueing delay (milliseconds, `AckTracker::take_queue_delay`). Returns true when the bit rate
    /// changed.
    pub fn update(&mut self, queue_delay_milliseconds: Option<f64>) -> bool {
        let Some(delay) = queue_delay_milliseconds else { return false };
        let previous = self.bit_rate;
        if delay > Self::CONGESTED_MILLISECONDS {
            self.clear_intervals = 0;
            self.bit_rate = Self::FLOOR_BIT_RATE.max((self.bit_rate as f64 * Self::DECREASE_FACTOR) as i64);
        } else if delay < Self::CLEAR_MILLISECONDS {
            self.clear_intervals += 1;
            if self.clear_intervals >= Self::CLEAR_INTERVALS_BEFORE_INCREASE {
                self.clear_intervals = 0;
                let factor =
                    if self.bit_rate < Self::MINIMUM_BIT_RATE { Self::INCREASE_FACTOR_BELOW_MINIMUM } else { Self::INCREASE_FACTOR };
                self.bit_rate = self.maximum_bit_rate.min((self.bit_rate as f64 * factor) as i64);
            }
        }
        self.bit_rate != previous
    }
}

/// Keeps the smallest round trip seen recently (the path's base delay) and the frames not yet acknowledged.
/// Times are seconds on any monotonic clock.
///
/// The queueing delay of a frame is its round trip above the base, less the time the frame itself takes on the path:
/// a large frame (a changed screen, a key frame) needs `bytes / speed` on a slow path even when nothing else waits, and
/// counting that as congestion pulled the bit rate down to its floor on an idle 8 Mbps path (W-23). The path's speed is
/// the fastest a large frame went during the last ten seconds; time spent behind other frames is left in, so a path that
/// cannot carry what is sent still lowers the bit rate. A large frame's speed is worked out against the current base
/// each time, not the base when it was acknowledged: at the start of a stream the first key frame is the only round
/// trip known, and measured against it the second key frame looked like 13 Mbps on an 8 Mbps path for ten seconds. Frames sent with `is_sample` false (refinements: optional,
/// sent back to back) teach the base and the speed but are no delay samples.
///
/// An interval's queueing delay is its smallest sample: a path that cannot carry what is sent (more video than it
/// takes, or other traffic) delays every frame, while a small frame that only waited behind one large frame sent just
/// before it is not congestion; on windows-pc a 45-byte frame 16 ms after an 89 KB one waited 90 ms and the average of the
/// two still pulled the bit rate down (W-23).
#[derive(Clone, Debug, Default)]
pub struct AckTracker {
    sent: HashMap<u32, SentFrame>,
    /// (time, round trip, the frame was small) of the frames acknowledged during the last ten seconds.
    round_trips: Vec<(f64, f64, bool)>,
    /// (time, bits, round trip) of the large frames acknowledged during the last ten seconds.
    speeds: Vec<(f64, f64, f64)>,
    /// The smallest delay sample (milliseconds) since `take_queue_delay`.
    smallest_delay: Option<f64>,
    /// When the last acknowledgement arrived, of any frame.
    last_acknowledgement: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct SentFrame {
    time: f64,
    bytes: usize,
    is_sample: bool,
}

impl AckTracker {
    const BASE_WINDOW: f64 = 10.0;
    const LOST_AFTER: f64 = 1.0;
    /// Smaller frames say little about the path's speed (their time is mostly the base round trip).
    pub const SPEED_SAMPLE_BYTES: usize = 16_384;
    /// When the base is a large frame's round trip (no small frame got through faster during the last ten seconds), a
    /// large frame closer to it than this (seconds) gives no speed: the difference is jitter, and dividing by it made the
    /// path look like gigabits per second for ten seconds. Below the clear threshold of `BitrateController` it could not
    /// tell queueing from serialization anyway.
    const MINIMUM_SPEED_GAP: f64 = 0.010;
    /// When the base is a small frame's round trip, a large frame's time above it is its own time on the path, also
    /// below 10 ms: a 50 KB frame takes 8 ms at 50 Mbps, and leaving it out left the path's speed unknown until a delayed
    /// frame measured itself and its delay was taken for its own time (review of f1bbcef..f1c51b2, 2026-12-04). Only a
    /// rounding difference (the same round trip twice) is left out.
    const MINIMUM_SPEED_GAP_ABOVE_SMALL_FRAME: f64 = 0.000_1;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn unacknowledged(&self) -> usize {
        self.sent.len()
    }

    /// Smallest round trip (seconds) during the last ten seconds.
    pub fn base_round_trip(&self) -> Option<f64> {
        self.round_trips.iter().map(|&(_, value, _)| value).reduce(f64::min)
    }

    /// True when the base round trip is a small frame's (below `SPEED_SAMPLE_BYTES`).
    fn is_base_small_frame(&self, base: f64) -> bool {
        self.round_trips.iter().any(|&(_, value, is_small)| is_small && value == base)
    }

    /// The path's speed (bits per second): the fastest large frame of the last ten seconds, None without one.
    pub fn path_bits_per_second(&self) -> Option<f64> {
        let base = self.base_round_trip()?;
        let minimum_gap =
            if self.is_base_small_frame(base) { Self::MINIMUM_SPEED_GAP_ABOVE_SMALL_FRAME } else { Self::MINIMUM_SPEED_GAP };
        self.speeds
            .iter()
            .filter(|&&(_, _, round_trip)| round_trip - base >= minimum_gap)
            .map(|&(_, bits, round_trip)| bits / (round_trip - base))
            .reduce(f64::max)
    }

    /// A frame of unknown size that counts as a delay sample (`did_send_frame` with 0 bytes).
    pub fn did_send(&mut self, sequence: u32, time: f64) {
        self.did_send_frame(sequence, time, 0, true);
    }

    pub fn did_send_frame(&mut self, sequence: u32, time: f64, bytes: usize, is_sample: bool) {
        self.sent.insert(sequence, SentFrame { time, bytes, is_sample });
    }

    /// Records an acknowledgement; frames sent before it that were never acknowledged count as handled too. Returns the
    /// frame's delay sample (milliseconds), None when it is none (unknown frame, no base yet, a refinement).
    pub fn did_acknowledge(&mut self, sequence: u32, time: f64) -> Option<f64> {
        self.last_acknowledgement = Some(time);
        let frame = self.sent.remove(&sequence)?;
        self.sent.retain(|_, sent| sent.time > frame.time);
        let round_trip = time - frame.time;
        self.round_trips.push((time, round_trip, frame.bytes < Self::SPEED_SAMPLE_BYTES));
        self.round_trips.retain(|&(at, _, _)| time - at <= Self::BASE_WINDOW);
        self.speeds.retain(|&(at, _, _)| time - at <= Self::BASE_WINDOW);
        if frame.bytes >= Self::SPEED_SAMPLE_BYTES {
            self.speeds.push((time, frame.bytes as f64 * 8.0, round_trip));
        }
        let base = self.base_round_trip()?;
        let above_base = round_trip - base;
        if !frame.is_sample {
            return None;
        }
        let own_time = self.path_bits_per_second().map_or(0.0, |speed| frame.bytes as f64 * 8.0 / speed);
        let delay = (above_base - own_time).max(0.0) * 1000.0;
        self.smallest_delay = Some(self.smallest_delay.map_or(delay, |smallest| smallest.min(delay)));
        Some(delay)
    }

    /// Drops frames that were never acknowledged within a second and their own time on the path, so a lost
    /// acknowledgement cannot stall the stream; but only when no acknowledgement at all came during that second and the
    /// time the largest frame on its way needs on the path, counted from the later of the last acknowledgement and the
    /// oldest frame on its way (after a pause the last acknowledgement is old, and before the first there is none). On a
    /// path slower than the video every frame takes more than a second while acknowledgements keep coming (one 175 KB
    /// frame takes 1.8 s at 96 KiB/s), and dropping those frames let the stream send past its window into the TCP
    /// buffer: the delay grew to 11 s at 96 KiB/s (M-09).
    pub fn expire(&mut self, time: f64) {
        let Some(oldest) = self.sent.values().map(|sent| sent.time).min_by(f64::total_cmp) else { return };
        let speed = self.path_bits_per_second();
        let own_time = |bytes: usize| speed.map_or(0.0, |speed| bytes as f64 * 8.0 / speed);
        let largest = self.sent.values().map(|sent| sent.bytes).max().unwrap_or(0);
        let silent_since = self.last_acknowledgement.map_or(oldest, |last| last.max(oldest));
        if time - silent_since < Self::LOST_AFTER + own_time(largest) {
            return;
        }
        self.sent.retain(|_, sent| time - sent.time < Self::LOST_AFTER + own_time(sent.bytes));
    }

    /// Frames allowed on the way: enough to cover the base round trip at `frame_rate`, plus two, and at least four.
    pub fn limit(&self, frame_rate: u32) -> usize {
        let round_trip = self.base_round_trip().unwrap_or(0.05);
        4.max((round_trip * f64::from(frame_rate)).ceil() as usize + 2)
    }

    /// The queueing delay (milliseconds) since the last call: the smallest sample. Without a sample, the oldest frame
    /// still on its way gives a lower bound when it has waited longer than congestion: on a slow path a frame can take
    /// more than the whole interval, and an interval without a sample changed nothing, so the bit rate stayed where it
    /// was (M-09). A shorter wait proves nothing and is no sample: counted as a clear interval it would raise the rate.
    pub fn take_queue_delay(&mut self, time: f64) -> Option<f64> {
        self.smallest_delay.take().or_else(|| self.pending_delay(time))
    }

    /// The oldest frame on its way that is a sample: its wait beyond the base and its own time on the path
    /// (milliseconds), None unless it is above the congestion threshold.
    fn pending_delay(&self, time: f64) -> Option<f64> {
        let base = self.base_round_trip()?;
        let oldest = self.sent.values().filter(|sent| sent.is_sample).min_by(|a, b| a.time.total_cmp(&b.time))?;
        let own_time = self.path_bits_per_second().map_or(0.0, |speed| oldest.bytes as f64 * 8.0 / speed);
        let delay = (time - oldest.time - base - own_time) * 1000.0;
        (delay > BitrateController::CONGESTED_MILLISECONDS).then_some(delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_on_queueing_and_recovers_slowly() {
        let mut controller = BitrateController::new(10_000_000);
        assert!(controller.update(Some(80.0)));
        assert_eq!(controller.bit_rate(), 7_000_000);
        controller.update(Some(80.0));
        assert_eq!(controller.bit_rate(), 4_900_000);
        // Three clear seconds before each step up.
        let steps = [controller.update(Some(2.0)), controller.update(Some(2.0)), controller.update(Some(2.0))];
        assert_eq!(steps, [false, false, true]);
        assert_eq!(controller.bit_rate(), 5_635_000);
        // In between neither counts nor undoes the clear seconds before it (W-23).
        let steps = [2.0, 20.0, 2.0, 2.0].map(|delay| controller.update(Some(delay)));
        assert_eq!(steps, [false, false, false, true]);
        assert_eq!(controller.bit_rate(), 6_480_249);
    }

    #[test]
    fn low_quality_halves_the_ceiling() {
        assert_eq!(BitrateController::maximum(20_000_000, StreamPriority::LowQuality), 10_000_000);
        assert_eq!(BitrateController::maximum(20_000_000, StreamPriority::Smoothness), 20_000_000);
        assert_eq!(BitrateController::maximum(20_000_000, StreamPriority::Sharpness), 20_000_000);
        assert_eq!(
            BitrateController::maximum(1_500_000, StreamPriority::LowQuality),
            BitrateController::MINIMUM_BIT_RATE
        );
    }

    #[test]
    fn stays_within_bounds() {
        let mut controller = BitrateController::new(2_000_000);
        for _ in 0..10 {
            controller.update(Some(500.0));
        }
        assert_eq!(controller.bit_rate(), BitrateController::FLOOR_BIT_RATE);
        for _ in 0..60 {
            controller.update(Some(0.0));
        }
        assert_eq!(controller.bit_rate(), 2_000_000);
        controller.set_maximum(1_500_000);
        assert_eq!(controller.bit_rate(), 1_500_000);
        assert!(!controller.update(None));
    }

    #[test]
    fn recommends_rates_by_pixels() {
        assert_eq!(recommended_bit_rate(VideoCodec::Hevc, 3200, 2000, 60), 23_040_000);
        assert_eq!(recommended_bit_rate(VideoCodec::H264, 1920, 1080, 60), 12_441_600);
        assert_eq!(recommended_bit_rate(VideoCodec::H264, 320, 240, 30), 4_000_000);
        assert_eq!(recommended_bit_rate(VideoCodec::H264, 5120, 2880, 60), 40_000_000);
    }

    #[test]
    fn measures_queueing_above_the_base_round_trip() {
        let mut tracker = AckTracker::new();
        tracker.did_send(1, 0.000);
        tracker.did_send(2, 0.016);
        assert_eq!(tracker.unacknowledged(), 2);
        tracker.did_acknowledge(1, 0.025); // 25 ms: the base
        tracker.did_acknowledge(2, 0.081); // 65 ms: 40 ms of queueing
        assert_eq!(tracker.unacknowledged(), 0);
        assert_eq!(tracker.base_round_trip(), Some(0.025));
        assert_eq!(tracker.take_queue_delay(0.081), Some(0.0)); // the smallest of 0 and 40
        tracker.did_send(3, 0.100);
        tracker.did_acknowledge(3, 0.165); // 65 ms again, alone in its interval
        let delay = tracker.take_queue_delay(0.165).unwrap();
        assert!((delay - 40.0).abs() < 0.001);
        assert_eq!(tracker.take_queue_delay(0.165), None);
    }

    #[test]
    fn limit_covers_the_round_trip() {
        let mut tracker = AckTracker::new();
        assert_eq!(tracker.limit(60), 5); // no measurement yet: 50 ms
        tracker.did_send(1, 0.0);
        tracker.did_acknowledge(1, 0.1); // 100 ms
        assert_eq!(tracker.limit(60), 8);
        tracker.did_send(2, 1.0);
        tracker.did_acknowledge(2, 1.01); // 10 ms becomes the base
        assert_eq!(tracker.limit(60), 4);
    }

    #[test]
    fn forgets_skipped_and_lost_frames() {
        let mut tracker = AckTracker::new();
        for sequence in 1..=5 {
            tracker.did_send(sequence, f64::from(sequence) * 0.016);
        }
        tracker.did_acknowledge(3, 0.1); // 1 and 2 were dropped by the client
        assert_eq!(tracker.unacknowledged(), 2);
        tracker.expire(1.2); // 4 and 5 never acknowledged
        assert_eq!(tracker.unacknowledged(), 0);
    }

    /// M-09: on a path slower than the video, acknowledgements come late but keep coming; the frames stay in the window.
    #[test]
    fn keeps_late_frames_while_acknowledgements_keep_coming() {
        let mut tracker = AckTracker::new();
        tracker.did_send(1, 0.0);
        tracker.did_acknowledge(1, 0.01); // base 10 ms
        tracker.did_send(2, 0.05);
        tracker.did_send(3, 0.10);
        tracker.did_acknowledge(2, 1.5); // late
        tracker.expire(1.6); // 3 is 1.5 s old, but an acknowledgement came 0.1 s ago
        assert_eq!(tracker.unacknowledged(), 1);
        let late = tracker.did_acknowledge(3, 2.4).unwrap(); // still a sample: 2.3 s above the base
        assert!((late - 2290.0).abs() < 0.001);
        tracker.did_send(4, 2.5);
        tracker.expire(3.3); // 4 is younger than a second
        assert_eq!(tracker.unacknowledged(), 1);
        tracker.expire(3.5); // nothing for 1.1 s: 4 counts as lost
        assert_eq!(tracker.unacknowledged(), 0);
    }

    /// M-09: an interval without an acknowledgement takes the oldest frame on its way as a lower bound, when it waited
    /// longer than congestion; its own time on the path and refinements do not count.
    #[test]
    fn an_interval_without_samples_takes_the_oldest_frame_on_its_way() {
        let mut tracker = AckTracker::new();
        tracker.did_send_frame(1, 0.0, 1_000, true);
        tracker.did_acknowledge(1, 0.004); // base 4 ms
        tracker.did_send_frame(2, 1.0, 100_000, true);
        tracker.did_acknowledge(2, 1.104); // 100 KB in 100 ms: 8 Mbps
        tracker.take_queue_delay(1.104);
        tracker.did_send_frame(3, 2.0, 100_000, false);
        assert_eq!(tracker.take_queue_delay(3.0), None); // a refinement
        tracker.did_acknowledge(3, 3.0);
        tracker.did_send_frame(4, 4.0, 100_000, true);
        assert_eq!(tracker.take_queue_delay(4.13), None); // 130 ms: 4 ms base, 100 ms its own, 26 ms waiting
        let delay = tracker.take_queue_delay(5.0).unwrap(); // 1 s: 896 ms waiting
        assert!((delay - 896.0).abs() < 0.001);
        tracker.did_acknowledge(4, 5.2);
        let sample = tracker.take_queue_delay(5.5).unwrap(); // a sample wins
        assert!((sample - 1096.0).abs() < 0.001);
    }

    /// M-09: 96 KiB/s (786 kbps) under a 4 Mbps stream of 20 frames a second, frames sent only while the window allows,
    /// and sized by the bit rate. The queue stops growing once the rate is below the path, and the rate comes back after.
    #[test]
    fn a_path_slower_than_one_megabit_settles() {
        let (mut tracker, mut controller) = (AckTracker::new(), BitrateController::new(4_000_000));
        let (mut busy_until, mut sequence, mut last_sent) = (0.0_f64, 0_u32, None::<f64>);
        let mut acks: Vec<(f64, u32)> = Vec::new();
        let mut delays: Vec<(f64, f64)> = Vec::new();
        let mut next_tick = 1.0;
        for step in 0..(72 * 20) {
            let time = f64::from(step) / 20.0;
            acks.sort_by(|a, b| a.0.total_cmp(&b.0));
            while acks.first().is_some_and(|&(at, _)| at <= time) {
                let (at, acknowledged) = acks.remove(0);
                tracker.did_acknowledge(acknowledged, at);
            }
            while next_tick <= time {
                controller.update(tracker.take_queue_delay(next_tick));
                next_tick += 1.0;
            }
            tracker.expire(time);
            if tracker.unacknowledged() >= tracker.limit(30) {
                continue;
            }
            let gap = last_sent.map_or(0.05, |last| (time - last).clamp(1.0 / 30.0, 0.5));
            let bytes = (controller.bit_rate() as f64 * gap / 8.0) as usize;
            last_sent = Some(time);
            sequence += 1;
            let speed = if (12.0..42.0).contains(&time) { 786_432.0 } else { 80_000_000.0 };
            busy_until = busy_until.max(time) + bytes as f64 * 8.0 / speed;
            tracker.did_send_frame(sequence, time, bytes, true);
            acks.push((busy_until + 0.01, sequence));
            delays.push((time, busy_until + 0.005 - time));
        }
        let last_capped: Vec<f64> = delays.iter().filter(|(time, _)| (32.0..42.0).contains(time)).map(|&(_, d)| d).collect();
        assert!(last_capped.iter().all(|&delay| delay < 1.0), "{last_capped:?}");
        assert!(controller.bit_rate() > BitrateController::FLOOR_BIT_RATE, "{}", controller.bit_rate());
    }

    /// Frames on a path of `speed` bits per second with a 4 ms base round trip, acknowledged when the last byte is
    /// through; the controller is fed once a second. Returns the bit rate after each second.
    fn run_on_path(speed: f64, seconds: u32, maximum: i64, frames: &[(f64, usize, bool)]) -> Vec<i64> {
        enum Event {
            Send(u32, usize, bool),
            Ack(u32),
            Tick,
        }
        let mut events: Vec<(f64, u8, Event)> = Vec::new();
        let mut busy_until = 0.0_f64;
        for (index, &(time, bytes, is_sample)) in frames.iter().enumerate() {
            let sequence = index as u32 + 1;
            busy_until = busy_until.max(time) + bytes as f64 * 8.0 / speed;
            events.push((time, 0, Event::Send(sequence, bytes, is_sample)));
            events.push((busy_until + 0.004, 1, Event::Ack(sequence)));
        }
        for second in 1..=seconds {
            events.push((f64::from(second), 2, Event::Tick));
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let (mut tracker, mut controller, mut rates) = (AckTracker::new(), BitrateController::new(maximum), Vec::new());
        for (time, _, event) in events {
            match event {
                Event::Send(sequence, bytes, is_sample) => tracker.did_send_frame(sequence, time, bytes, is_sample),
                Event::Ack(sequence) => {
                    tracker.did_acknowledge(sequence, time);
                }
                Event::Tick => {
                    controller.update(tracker.take_queue_delay(time));
                    rates.push(controller.bit_rate());
                }
            }
        }
        rates
    }

    #[test]
    fn large_frames_and_refinements_on_an_idle_slow_path_keep_the_bit_rate() {
        // W-23 as measured on windows-pc with Tailscale held to 8 Mbps (`docs/tests/w23-bitrate-20261203`): every 3 s the
        // whole window changes (89 KB) and a 45-byte frame follows 16 ms later, waiting behind it; 0.45 s later the 12
        // refinements go back to back with the sizes measured, in the next second. The path is idle 90 % of the time.
        const REFINEMENTS: [usize; 12] = [72_000, 240, 570, 5_200, 38_000, 150, 230, 5_000, 26_000, 250, 550, 4_600];
        let mut frames = Vec::new();
        for cycle in 0..10 {
            let start = 0.7 + f64::from(cycle) * 3.0;
            frames.push((start, 89_000, true));
            frames.push((start + 0.016, 45, true));
            for (index, &bytes) in REFINEMENTS.iter().enumerate() {
                frames.push((start + 0.45 + index as f64 * 0.016, bytes, false));
            }
        }
        let rates = run_on_path(8_000_000.0, 30, 4_000_000, &frames);
        assert!(rates.iter().all(|&rate| rate == 4_000_000), "{rates:?}");
    }

    #[test]
    fn the_key_frames_at_the_start_do_not_overstate_the_path_speed() {
        // windows-pc, Tailscale held to 8 Mbps, nothing else on the path (`after3b-throttle8`): the stream opens with an
        // 85 KB key frame, the client's key frame request brings a 222 KB one after it, then the window changes every
        // 3 s (113 KB and a 45-byte follower) and 12 refinements follow. While only the first key frame was
        // acknowledged, it was the base round trip, so the second one looked like 13 Mbps for ten seconds and the
        // changed frames lost 40 ms each to that guess: the bit rate fell to 2 Mbps.
        const REFINEMENTS: [usize; 12] = [72_000, 240, 570, 5_200, 38_000, 150, 230, 5_000, 26_000, 250, 550, 4_600];
        let mut frames = vec![(0.0, 85_000, true), (0.1, 222_000, true)];
        for cycle in 0..10 {
            let start = 2.4 + f64::from(cycle) * 3.0;
            frames.push((start, 113_000, true));
            frames.push((start + 0.016, 45, true));
            for (index, &bytes) in REFINEMENTS.iter().enumerate() {
                frames.push((start + 0.55 + index as f64 * 0.016, bytes, false));
            }
        }
        let rates = run_on_path(8_000_000.0, 30, 4_000_000, &frames);
        assert!(rates.iter().all(|&rate| rate == 4_000_000), "{rates:?}");
    }

    #[test]
    fn jitter_above_the_base_does_not_make_the_path_look_infinitely_fast() {
        // Two 85 KB frames 0.5 ms apart in round trip, and no small frame to give a lower base (review R1, 2026-12-03).
        let mut tracker = AckTracker::new();
        tracker.did_send_frame(1, 0.0, 85_000, true);
        tracker.did_acknowledge(1, 0.0890);
        tracker.did_send_frame(2, 1.0, 85_000, true);
        tracker.did_acknowledge(2, 1.0895);
        assert_eq!(tracker.path_bits_per_second(), None);
        // The same round trip twice, differing only by floating-point rounding.
        let mut tracker = AckTracker::new();
        tracker.did_send_frame(1, 1.0, 20_000, true);
        tracker.did_acknowledge(1, 1.32);
        tracker.did_send_frame(2, 2.0, 20_000, true);
        tracker.did_acknowledge(2, 2.32);
        assert_eq!(tracker.path_bits_per_second(), None);
    }

    #[test]
    fn a_path_slower_than_the_stream_still_lowers_the_bit_rate() {
        // 30 frames a second of 20 KB (4.8 Mbps) on a 2 Mbps path: the frames wait behind each other.
        let frames: Vec<_> = (0..300).map(|index| (f64::from(index) / 30.0, 20_000, true)).collect();
        let rates = run_on_path(2_000_000.0, 10, 4_000_000, &frames);
        assert!(rates[2] < 4_000_000, "{rates:?}");
    }
}
