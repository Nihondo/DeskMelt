//! `DMAudio/AudioJitterPolicy.swift`: decides when queued remote sound starts playing and which packets are dropped,
//! so that the delay follows how evenly packets arrive.
//!
//! `margin` is the sound that should still be queued when a packet arrives: one packet at first (20 ms from
//! ScreenCaptureKit, 10 ms from a process tap, 10 ms from the Windows server), one more after each underrun, one less
//! after `RELAX_SECONDS` without one. Sound that stays queued beyond it by a whole packet for `TRIM_WINDOW` (left over
//! from a burst after a stall) is cut one packet at a time, and more than `HEADROOM` beyond it is dropped at once, so
//! that a hiccup does not keep the delay up.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Schedule,
    /// Schedule the packet and start (or resume) playback.
    ScheduleAndStart,
    Drop,
}

pub const MAXIMUM_MARGIN: f64 = 0.1;
/// Sound played without an underrun before the margin shrinks by one step.
pub const RELAX_SECONDS: f64 = 10.0;
/// How long the queue must stay a whole packet above the margin before one packet is cut.
pub const TRIM_WINDOW: f64 = 2.0;
/// Queued sound beyond the margin and the new packet at which packets are dropped down to the margin.
pub const HEADROOM: f64 = 0.08;
/// Running dry and then waiting at least this long for the next packet is a pause in the sound, not an underrun.
pub const PAUSE_SECONDS: f64 = 0.5;
/// Queued durations come from frame counts; they are compared with some slack.
const TOLERANCE: f64 = 0.001;

// parity: P-audio-jitter
#[derive(Clone, Debug)]
pub struct AudioJitterPolicy {
    /// None until the first packet tells how long packets are.
    margin: Option<f64>,
    is_playing: bool,
    dropped_packets: u32,
    underruns: u32,
    is_draining: bool,
    /// Ran dry; counted as an underrun when the next packet arrives soon enough.
    ran_dry: bool,
    stable_seconds: f64,
    window_seconds: f64,
    window_lowest: f64,
}

/// The same start as `new(None)` (the Swift `AudioJitterPolicy()`): a derived default would start the trim window's
/// lowest level at 0 instead of infinity, so the tests would exercise another state than the clients use.
impl Default for AudioJitterPolicy {
    fn default() -> Self {
        Self::new(None)
    }
}

impl AudioJitterPolicy {
    pub fn new(margin: Option<f64>) -> Self {
        Self {
            margin,
            is_playing: false,
            dropped_packets: 0,
            underruns: 0,
            is_draining: false,
            ran_dry: false,
            stable_seconds: 0.0,
            window_seconds: 0.0,
            window_lowest: f64::INFINITY,
        }
    }

    pub fn margin(&self) -> Option<f64> {
        self.margin
    }

    pub fn is_playing(&self) -> bool {
        self.is_playing
    }

    pub fn dropped_packets(&self) -> u32 {
        self.dropped_packets
    }

    pub fn underruns(&self) -> u32 {
        self.underruns
    }

    /// `queued_seconds`: audio scheduled but not yet played; `packet_seconds`: duration of the new packet;
    /// `since_previous`: time since the previous packet arrived.
    pub fn decide(&mut self, queued_seconds: f64, packet_seconds: f64, since_previous: f64) -> Decision {
        let mut margin = self.margin.unwrap_or(packet_seconds);
        let decision = self.decide_with(&mut margin, queued_seconds, packet_seconds, since_previous);
        self.margin = Some(margin);
        decision
    }

    fn decide_with(&mut self, margin: &mut f64, queued: f64, packet: f64, since_previous: f64) -> Decision {
        if self.ran_dry {
            self.ran_dry = false;
            if since_previous < PAUSE_SECONDS {
                self.underruns += 1;
                *margin = MAXIMUM_MARGIN.max(packet).min(*margin + packet);
                self.stable_seconds = 0.0;
            }
        }
        if !self.is_playing {
            if queued < *margin - TOLERANCE {
                return Decision::Schedule;
            }
            self.is_playing = true;
            self.start_window();
            return Decision::ScheduleAndStart;
        }
        if self.relax(packet) {
            *margin = packet.max(*margin - packet);
        }
        if queued > *margin + HEADROOM + TOLERANCE {
            self.is_draining = true;
        }
        if self.is_draining {
            if queued > *margin + TOLERANCE {
                self.dropped_packets += 1;
                return Decision::Drop;
            }
            self.is_draining = false;
            self.start_window();
        }
        self.window_lowest = self.window_lowest.min(queued);
        self.window_seconds += packet;
        if self.window_seconds >= TRIM_WINDOW - TOLERANCE {
            let excess = self.window_lowest - *margin;
            self.start_window();
            if excess >= packet - TOLERANCE {
                self.dropped_packets += 1;
                return Decision::Drop;
            }
        }
        Decision::Schedule
    }

    /// Everything scheduled has been played.
    pub fn underrun(&mut self) {
        if !self.is_playing {
            return;
        }
        self.is_playing = false;
        self.is_draining = false;
        self.ran_dry = true;
    }

    /// Starts filling again; keeps the margin learned so far.
    pub fn reset(&mut self) {
        *self = Self::new(self.margin);
    }

    /// True when the margin may shrink by a step.
    fn relax(&mut self, seconds: f64) -> bool {
        self.stable_seconds += seconds;
        if self.stable_seconds < RELAX_SECONDS - TOLERANCE {
            return false;
        }
        self.stable_seconds = 0.0;
        true
    }

    fn start_window(&mut self) {
        self.window_seconds = 0.0;
        self.window_lowest = f64::INFINITY;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scenarios of `Tests/Fixtures/client/audio-jitter.json`, run by the Swift `AudioJitterFixtureTests` too.
    #[test]
    fn shared_scenarios() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/audio-jitter.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        for scenario in fixture["scenarios"].as_array().unwrap() {
            let mut policy = AudioJitterPolicy::new(None);
            assert_eq!(scenario["ops"].as_array().unwrap().len(), scenario["expected"].as_array().unwrap().len(), "{}: one expectation per op", scenario["name"]);
            for (index, (op, want)) in
                scenario["ops"].as_array().unwrap().iter().zip(scenario["expected"].as_array().unwrap()).enumerate()
            {
                let decision = if let Some(values) = op["decide"].as_array() {
                    let value = |i: usize| values[i].as_f64().unwrap();
                    Some(match policy.decide(value(0), value(1), value(2)) {
                        Decision::Schedule => "schedule",
                        Decision::ScheduleAndStart => "scheduleAndStart",
                        Decision::Drop => "drop",
                    })
                } else if op.get("underrun").is_some() {
                    policy.underrun();
                    None
                } else if op.get("reset").is_some() {
                    policy.reset();
                    None
                } else {
                    panic!("{} #{index}: unknown op {op}", scenario["name"]);
                };
                let place = format!("{} #{index}", scenario["name"]);
                assert_eq!(decision, want["decision"].as_str(), "{place}");
                assert!((policy.margin().unwrap_or(-1.0) - want["margin"].as_f64().unwrap_or(-1.0)).abs() < 1e-9, "{place} margin");
                assert_eq!(policy.is_playing(), want["isPlaying"].as_bool().unwrap(), "{place} playing");
                assert_eq!(u64::from(policy.dropped_packets()), want["dropped"].as_u64().unwrap(), "{place} dropped");
                assert_eq!(u64::from(policy.underruns()), want["underruns"].as_u64().unwrap(), "{place} underruns");
            }
        }
    }

    const PACKET: f64 = 0.02;

    /// Feeds packets that find `queued` seconds still queued; returns the decisions.
    fn feed(policy: &mut AudioJitterPolicy, queued: f64, seconds: f64) -> Vec<Decision> {
        (0..(seconds / PACKET).round() as usize).map(|_| policy.decide(queued, PACKET, PACKET)).collect()
    }

    #[test]
    fn waits_for_the_margin_before_starting() {
        let mut policy = AudioJitterPolicy::default();
        assert_eq!(policy.decide(0.0, PACKET, 0.0), Decision::Schedule);
        assert!(!policy.is_playing());
        assert_eq!(policy.decide(0.02, PACKET, 0.0), Decision::ScheduleAndStart);
        assert!(policy.is_playing());
        assert_eq!(policy.decide(0.02, PACKET, 0.0), Decision::Schedule);
    }

    #[test]
    fn drops_down_to_the_margin_when_too_much_is_queued() {
        let mut policy = AudioJitterPolicy::default();
        policy.decide(0.02, PACKET, 0.0);
        assert_eq!(policy.decide(0.10, PACKET, 0.0), Decision::Schedule);
        assert_eq!(policy.decide(0.12, PACKET, 0.0), Decision::Drop);
        // Keeps dropping while playback drains the queue, until it is back to the margin.
        assert_eq!(policy.decide(0.08, PACKET, 0.0), Decision::Drop);
        assert_eq!(policy.decide(0.02, PACKET, 0.0), Decision::Schedule);
        assert_eq!(policy.decide(0.04, PACKET, 0.0), Decision::Schedule);
        assert_eq!(policy.dropped_packets(), 2);
    }

    /// A packet more than needed, left over from a burst, is cut after a while instead of delaying the sound for good.
    #[test]
    fn trims_sound_that_stays_queued_beyond_the_margin() {
        let mut policy = AudioJitterPolicy::default();
        policy.decide(0.02, PACKET, 0.0);
        let decisions = feed(&mut policy, 0.04, TRIM_WINDOW);
        assert_eq!(decisions.iter().filter(|&&decision| decision == Decision::Drop).count(), 1);
        assert_eq!(decisions.last(), Some(&Decision::Drop));
        // At the margin nothing is cut.
        assert!(!feed(&mut policy, 0.02, TRIM_WINDOW * 3.0).contains(&Decision::Drop));
        assert_eq!(policy.dropped_packets(), 1);
    }

    #[test]
    fn grows_the_margin_after_an_underrun_and_shrinks_it_when_steady() {
        let mut policy = AudioJitterPolicy::default();
        policy.decide(0.02, PACKET, 0.0);
        policy.underrun();
        assert_eq!(policy.decide(0.0, PACKET, 0.06), Decision::Schedule);
        assert_eq!(policy.underruns(), 1);
        assert!((policy.margin().unwrap() - 0.04).abs() < 0.001);
        assert_eq!(policy.decide(0.02, PACKET, PACKET), Decision::Schedule);
        assert_eq!(policy.decide(0.04, PACKET, PACKET), Decision::ScheduleAndStart);
        feed(&mut policy, 0.04, RELAX_SECONDS);
        assert!((policy.margin().unwrap() - PACKET).abs() < 0.001);
    }

    /// Margins are counted in packets: 10 ms packets from a process tap keep 10 ms.
    #[test]
    fn the_margin_follows_the_packet_duration() {
        let mut policy = AudioJitterPolicy::default();
        assert_eq!(policy.decide(0.0, 0.01, 0.0), Decision::Schedule);
        assert_eq!(policy.margin(), Some(0.01));
        assert_eq!(policy.decide(0.01, 0.01, 0.0), Decision::ScheduleAndStart);
        policy.underrun();
        policy.decide(0.0, 0.01, 0.01);
        assert!((policy.margin().unwrap() - 0.02).abs() < 0.001);
    }

    #[test]
    fn a_pause_in_the_sound_is_not_an_underrun() {
        let mut policy = AudioJitterPolicy::default();
        policy.decide(0.02, PACKET, 0.0);
        policy.underrun();
        policy.decide(0.0, PACKET, 2.0);
        assert_eq!(policy.underruns(), 0);
        assert_eq!(policy.margin(), Some(PACKET));
        // Running dry before playback started is not an underrun either.
        let mut idle = AudioJitterPolicy::default();
        idle.underrun();
        idle.decide(0.0, PACKET, PACKET);
        assert_eq!(idle.underruns(), 0);
    }

    #[test]
    fn reset_keeps_the_margin() {
        let mut policy = AudioJitterPolicy::new(Some(0.06));
        policy.decide(0.06, PACKET, 0.0);
        policy.reset();
        assert!(!policy.is_playing());
        assert_eq!(policy.margin(), Some(0.06));
    }
}
