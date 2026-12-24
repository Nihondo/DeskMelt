//! What a client's overlay shows of a stream the server sends nothing of (G-78), shared with Swift's `IdleStreamStats`
//! (P-stats-idle). The meter (`stats_meter.rs`) measures only when packets arrive; `HostConnection` applies this rule when the
//! server's statistics arrive.

use crate::overlay::StreamStats;

// parity: P-stats-idle
/// What the overlay shows once the server says it sent no frame of the stream during its last second (`serverStats`,
/// every second, also while nothing moves): no frames, no bits, no latency, the last picture size. The meter measures only
/// when packets arrive, so without this a still or hidden window kept its last frame rate on screen (G-78). None when
/// nothing is to change: frames were sent, nothing was measured yet, or the overlay already shows the idle values.
pub fn idle_stats(previous: Option<&StreamStats>, server_sent_frames: i64) -> Option<StreamStats> {
    let previous = previous.filter(|_| server_sent_frames == 0)?;
    let idle = StreamStats {
        frames_per_second: 0.0,
        megabits_per_second: 0.0,
        latency_milliseconds: None,
        pixel_width: previous.pixel_width,
        pixel_height: previous.pixel_height,
    };
    (*previous != idle).then_some(idle)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Tests/Fixtures/client/stats-idle.json`, which Swift's `IdleStreamStatsTests` passes too (P-stats-idle).
    #[test]
    fn the_idle_cases_shared_with_swift_give_the_same_answer() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/stats-idle.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let stats = |value: &serde_json::Value| {
            (!value.is_null()).then(|| StreamStats {
                frames_per_second: value["framesPerSecond"].as_f64().unwrap(),
                megabits_per_second: value["megabitsPerSecond"].as_f64().unwrap(),
                latency_milliseconds: value["latencyMilliseconds"].as_f64(),
                pixel_width: value["pixelWidth"].as_i64().unwrap(),
                pixel_height: value["pixelHeight"].as_i64().unwrap(),
            })
        };
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 8);
        for case in cases {
            let previous = stats(&case["previous"]);
            let result = idle_stats(previous.as_ref(), case["serverSentFrames"].as_i64().unwrap());
            assert_eq!(result, stats(&case["idle"]), "{}", case["name"]);
        }
    }
}
