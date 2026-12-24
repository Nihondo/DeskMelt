//! When a video decoder has to start over, and when to ask the server for a key frame: the policy of the Windows
//! client's `viewer/decoder.rs` (a missing frame, a stream that starts with a delta frame, an unreadable or
//! undecodable frame), without the decoder itself, so that the Android client shares it (A-01, S-A3) and it can be
//! tested here.
//!
//! The decoder thread feeds every packet to [`StreamRecovery::packet`], acknowledges it (`FrameAck`) whatever the
//! answer is (the server limits unacknowledged frames), and does what [`Decision`] says. Frames are shown in decode
//! order (no B-frames), so a delta frame that follows a gap would reference a frame that never arrived.

use std::time::{Duration, Instant};

/// At most one key frame request per this long (about two a second), so that a run of broken frames asks once.
pub const KEY_FRAME_REQUEST_INTERVAL: Duration = Duration::from_millis(500);

/// What to do with one packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    /// Throw away what the decoder holds (flush it) before the packet.
    pub resets_decoder: bool,
    /// Feed the packet to the decoder. False while waiting for a key frame.
    pub decodes: bool,
    /// Send `RequestKeyFrame` now, and why (for the log). `None` when none is due.
    pub requests_key_frame: Option<&'static str>,
}

// parity: P-decode-recovery
/// The state of one stream's recovery. One per stream; [`rebind`](Self::rebind) when the stream is replaced.
#[derive(Debug)]
pub struct StreamRecovery {
    seen_key_frame: bool,
    expected_sequence: Option<u32>,
    last_request: Option<Instant>,
    interval: Duration,
}

impl Default for StreamRecovery {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamRecovery {
    pub fn new() -> Self {
        Self::with_interval(KEY_FRAME_REQUEST_INTERVAL)
    }

    pub fn with_interval(interval: Duration) -> Self {
        Self { seen_key_frame: false, expected_sequence: None, last_request: None, interval }
    }

    /// The stream is another one now (a reattach after a reconnect): the sequence starts over and a key frame is needed.
    pub fn rebind(&mut self) {
        self.seen_key_frame = false;
        self.expected_sequence = None;
    }

    /// Judges a packet by its sequence number and kind, before it is converted or decoded.
    pub fn packet(&mut self, frame_sequence: u32, is_key_frame: bool, now: Instant) -> Decision {
        let mut resets_decoder = false;
        let mut requests_key_frame = None;
        if let Some(expected) = self.expected_sequence
            && frame_sequence != expected
            && !is_key_frame
        {
            // A frame is missing; later delta frames would reference it.
            self.seen_key_frame = false;
            resets_decoder = true;
            requests_key_frame = self.request("a gap in the frames", now);
        }
        self.expected_sequence = Some(frame_sequence.wrapping_add(1));
        if !self.seen_key_frame && !is_key_frame {
            requests_key_frame = requests_key_frame.or_else(|| self.request("the stream starts with a delta frame", now));
            return Decision { resets_decoder, decodes: false, requests_key_frame };
        }
        Decision { resets_decoder, decodes: true, requests_key_frame }
    }

    /// The key frame went into the decoder: delta frames may follow.
    pub fn decoded_key_frame(&mut self) {
        self.seen_key_frame = true;
    }

    /// The packet could not be converted (its NAL units do not parse): only a key frame request.
    pub fn unreadable(&mut self, now: Instant) -> Option<&'static str> {
        self.request("a frame that cannot be read", now)
    }

    /// The decoder refused or failed on a frame: start over from the next key frame (the caller flushes the decoder).
    pub fn decoding_failed(&mut self, now: Instant) -> Option<&'static str> {
        self.seen_key_frame = false;
        self.request("a decoding error", now)
    }

    fn request(&mut self, why: &'static str, now: Instant) -> Option<&'static str> {
        let is_due = self.last_request.is_none_or(|at| now.saturating_duration_since(at) >= self.interval);
        if is_due {
            self.last_request = Some(now);
            Some(why)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scenarios of `Tests/Fixtures/client/decode-recovery.json`, run by the Swift `StreamRecoveryFixtureTests` too.
    #[test]
    fn shared_scenarios() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/decode-recovery.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let base = Instant::now();
        let ms = |value: &serde_json::Value| base + Duration::from_millis(value.as_u64().unwrap());
        for scenario in fixture["scenarios"].as_array().unwrap() {
            let mut recovery = StreamRecovery::new();
            assert_eq!(scenario["ops"].as_array().unwrap().len(), scenario["expected"].as_array().unwrap().len(), "{}: one expectation per op", scenario["name"]);
            for (index, (op, want)) in
                scenario["ops"].as_array().unwrap().iter().zip(scenario["expected"].as_array().unwrap()).enumerate()
            {
                let place = format!("{} #{index}", scenario["name"]);
                if let Some(packet) = op["packet"].as_array() {
                    let decision =
                        recovery.packet(packet[0].as_u64().unwrap() as u32, packet[1].as_bool().unwrap(), ms(&packet[2]));
                    assert_eq!(decision.resets_decoder, want["resetsDecoder"].as_bool().unwrap(), "{place} reset");
                    assert_eq!(decision.decodes, want["decodes"].as_bool().unwrap(), "{place} decodes");
                    assert_eq!(decision.requests_key_frame, want["requestsKeyFrame"].as_str(), "{place} request");
                } else if op.get("decodedKeyFrame").is_some() {
                    recovery.decoded_key_frame();
                } else if let Some(time) = op.get("unreadable") {
                    assert_eq!(recovery.unreadable(ms(time)), want["requestsKeyFrame"].as_str(), "{place}");
                } else if let Some(time) = op.get("decodingFailed") {
                    assert_eq!(recovery.decoding_failed(ms(time)), want["requestsKeyFrame"].as_str(), "{place}");
                } else if op.get("rebind").is_some() {
                    recovery.rebind();
                } else {
                    panic!("{place}: unknown op {op}");
                }
            }
        }
    }

    fn at(milliseconds: u64, base: Instant) -> Instant {
        base + Duration::from_millis(milliseconds)
    }

    #[test]
    fn a_stream_that_starts_with_a_key_frame_decodes_everything_after_it() {
        let base = Instant::now();
        let mut recovery = StreamRecovery::new();
        let first = recovery.packet(10, true, base);
        assert_eq!(first, Decision { resets_decoder: false, decodes: true, requests_key_frame: None });
        recovery.decoded_key_frame();
        for (index, sequence) in (11..15).enumerate() {
            let decision = recovery.packet(sequence, false, at(index as u64, base));
            assert_eq!(decision, Decision { resets_decoder: false, decodes: true, requests_key_frame: None });
        }
    }

    #[test]
    fn a_stream_that_starts_with_a_delta_frame_waits_and_asks_once_per_interval() {
        let base = Instant::now();
        let mut recovery = StreamRecovery::new();
        let first = recovery.packet(0, false, base);
        assert!(!first.decodes && !first.resets_decoder);
        assert_eq!(first.requests_key_frame, Some("the stream starts with a delta frame"));
        // The next frames within the interval do not ask again.
        assert_eq!(recovery.packet(1, false, at(100, base)).requests_key_frame, None);
        assert_eq!(recovery.packet(2, false, at(499, base)).requests_key_frame, None);
        assert_eq!(recovery.packet(3, false, at(500, base)).requests_key_frame, Some("the stream starts with a delta frame"));
        // The key frame ends the wait.
        assert!(recovery.packet(4, true, at(520, base)).decodes);
    }

    #[test]
    fn a_gap_resets_the_decoder_and_waits_for_a_key_frame() {
        let base = Instant::now();
        let mut recovery = StreamRecovery::new();
        recovery.packet(0, true, base);
        recovery.decoded_key_frame();
        assert!(recovery.packet(1, false, at(10, base)).decodes);
        // 2 and 3 never arrive.
        let gap = recovery.packet(4, false, at(20, base));
        assert_eq!(gap, Decision { resets_decoder: true, decodes: false, requests_key_frame: Some("a gap in the frames") });
        // Delta frames in order after the gap are still skipped until a key frame.
        assert!(!recovery.packet(5, false, at(30, base)).decodes);
        let key = recovery.packet(9, true, at(40, base));
        assert_eq!(key, Decision { resets_decoder: false, decodes: true, requests_key_frame: None });
    }

    #[test]
    fn a_key_frame_after_a_gap_is_taken_without_a_reset() {
        let base = Instant::now();
        let mut recovery = StreamRecovery::new();
        recovery.packet(0, true, base);
        recovery.decoded_key_frame();
        let decision = recovery.packet(7, true, at(10, base));
        assert_eq!(decision, Decision { resets_decoder: false, decodes: true, requests_key_frame: None });
    }

    #[test]
    fn the_sequence_number_wraps() {
        let base = Instant::now();
        let mut recovery = StreamRecovery::new();
        recovery.packet(u32::MAX - 1, true, base);
        recovery.decoded_key_frame();
        assert!(recovery.packet(u32::MAX, false, at(1, base)).decodes);
        let wrapped = recovery.packet(0, false, at(2, base));
        assert_eq!(wrapped, Decision { resets_decoder: false, decodes: true, requests_key_frame: None });
    }

    #[test]
    fn a_decoding_failure_starts_over_and_the_request_is_rate_limited() {
        let base = Instant::now();
        let mut recovery = StreamRecovery::new();
        recovery.packet(0, true, base);
        recovery.decoded_key_frame();
        assert_eq!(recovery.decoding_failed(at(10, base)), Some("a decoding error"));
        // Delta frames now wait; a second failure within the interval does not ask again.
        assert!(!recovery.packet(1, false, at(20, base)).decodes);
        assert_eq!(recovery.decoding_failed(at(30, base)), None);
        assert_eq!(recovery.unreadable(at(600, base)), Some("a frame that cannot be read"));
    }

    #[test]
    fn rebind_forgets_the_sequence_and_the_key_frame() {
        let base = Instant::now();
        let mut recovery = StreamRecovery::with_interval(Duration::ZERO);
        recovery.packet(0, true, base);
        recovery.decoded_key_frame();
        recovery.rebind();
        // A new stream numbers from anywhere: no gap is reported, but a delta frame needs its key frame first.
        let decision = recovery.packet(500, false, at(1, base));
        assert_eq!(
            decision,
            Decision { resets_decoder: false, decodes: false, requests_key_frame: Some("the stream starts with a delta frame") }
        );
    }
}
