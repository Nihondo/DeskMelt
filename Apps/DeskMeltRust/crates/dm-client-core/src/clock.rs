//! `DMTransport/HostClock.swift`: the client's monotonic clock in nanoseconds, and the estimate of how far the
//! server's clock is from it, made from ping/pong exchanges.
//!
//! The server clock's origin is its own (the Mac's uptime clock, the Windows server's performance counter): only
//! differences within one clock mean anything, which is why the offset is estimated rather than assumed.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Instant;

/// Nanoseconds on a monotonic clock, from an arbitrary start (the first call of this process).
pub fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// `server clock - client clock` of one server, kept by the application from that server's pongs and read by the threads
/// that decode its video, for measuring latency. There is one for each server: every server has a clock of its own, so a
/// value shared by all would be overwritten by whichever pong came last.
#[derive(Default)]
pub struct ClockShare {
    offset: AtomicI64,
    known: AtomicBool,
}

impl ClockShare {
    pub fn set(&self, offset: Option<i64>) {
        if let Some(offset) = offset {
            self.offset.store(offset, Ordering::Relaxed);
        }
        self.known.store(offset.is_some(), Ordering::Relaxed);
    }

    pub fn get(&self) -> Option<i64> {
        self.known.load(Ordering::Relaxed).then(|| self.offset.load(Ordering::Relaxed))
    }
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    round_trip: i64,
    offset: i64,
}

/// Estimates `server clock - client clock` from ping/pong exchanges. The sample with the shortest round trip is
/// trusted most, because its midpoint error is the smallest.
#[derive(Clone, Debug)]
pub struct ClockOffsetEstimator {
    samples: Vec<Sample>,
    capacity: usize,
}

impl Default for ClockOffsetEstimator {
    fn default() -> Self {
        Self::new(16)
    }
}

impl ClockOffsetEstimator {
    pub fn new(capacity: usize) -> Self {
        Self { samples: Vec::new(), capacity }
    }

    /// `client_sent` and `client_received` on the client clock around a ping, `server_time` from the pong.
    pub fn add(&mut self, client_sent: u64, server_time: u64, client_received: u64) {
        if client_received < client_sent {
            return;
        }
        let round_trip = (client_received - client_sent) as i64;
        let midpoint = client_sent as i64 + round_trip / 2;
        self.samples.push(Sample { round_trip, offset: server_time as i64 - midpoint });
        if self.samples.len() > self.capacity {
            let excess = self.samples.len() - self.capacity;
            self.samples.drain(..excess);
        }
    }

    /// `server clock - client clock` in nanoseconds, or None before the first sample.
    pub fn offset(&self) -> Option<i64> {
        self.samples.iter().min_by_key(|sample| sample.round_trip).map(|sample| sample.offset)
    }

    /// The most recent round trip in nanoseconds.
    pub fn last_round_trip(&self) -> Option<i64> {
        self.samples.last().map(|sample| sample.round_trip)
    }

    /// A server timestamp on the client clock.
    pub fn client_time(&self, server_time: u64) -> Option<i64> {
        self.offset().map(|offset| server_time as i64 - offset)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_server_keeps_its_own_offset() {
        // Two servers with clocks far apart: one's updates never change what the other's windows read.
        let (mac, windows) = (super::ClockShare::default(), super::ClockShare::default());
        assert_eq!(mac.get(), None);
        mac.set(Some(5_000_000_000));
        windows.set(Some(-42_000_000));
        for _ in 0..3 {
            mac.set(Some(5_000_000_100));
            windows.set(Some(-41_999_900));
        }
        assert_eq!(mac.get(), Some(5_000_000_100));
        assert_eq!(windows.get(), Some(-41_999_900));
        // Not known any more (the connection dropped): only that server's reading goes.
        windows.set(None);
        assert_eq!(windows.get(), None);
        assert_eq!(mac.get(), Some(5_000_000_100));
    }

    use super::*;

    #[test]
    fn no_offset_before_the_first_sample() {
        let estimator = ClockOffsetEstimator::default();
        assert_eq!(estimator.offset(), None);
        assert_eq!(estimator.last_round_trip(), None);
        assert_eq!(estimator.client_time(5), None);
    }

    #[test]
    fn the_shortest_round_trip_wins() {
        let mut estimator = ClockOffsetEstimator::default();
        // The server clock is 1_000 ns ahead. A slow exchange with an uneven path guesses 1_300; a fast one 1_000.
        estimator.add(0, 1_000 + 700, 800);
        estimator.add(10_000, 10_000 + 1_000 + 50, 10_100);
        assert_eq!(estimator.offset(), Some(1_000));
        assert_eq!(estimator.last_round_trip(), Some(100));
        assert_eq!(estimator.client_time(11_000), Some(10_000));
    }

    #[test]
    fn a_reply_that_arrives_before_it_was_sent_is_ignored() {
        let mut estimator = ClockOffsetEstimator::default();
        estimator.add(500, 600, 400);
        assert_eq!(estimator.offset(), None);
    }

    #[test]
    fn only_the_last_samples_are_kept() {
        let mut estimator = ClockOffsetEstimator::new(2);
        estimator.add(0, 1_000, 10); // round trip 10, offset 995: the best, until it is pushed out
        assert_eq!(estimator.offset(), Some(995));
        estimator.add(100, 1_150, 300); // round trip 200, offset 950
        estimator.add(400, 1_500, 700); // round trip 300, offset 950
        assert_eq!(estimator.offset(), Some(950));
        assert_eq!(estimator.last_round_trip(), Some(300));
    }

    #[test]
    fn now_does_not_go_backwards() {
        let first = now();
        let second = now();
        assert!(second >= first);
    }
}
