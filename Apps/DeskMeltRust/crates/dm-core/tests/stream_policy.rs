//! The cases of `Packages/DeskMeltKit/Tests/Fixtures/server/stream-policy.json` (P-bitrate, P-capture-scale, P-video-limit,
//! P-stream-activity), run by the Swift `StreamPolicyFixtureTests` / `StreamActivityFixtureTests` too: the Mac and the
//! Windows server adapt a stream's bit rate, scale, size and frames the same way.

use std::time::Duration;

use dm_core::flow::{AckTracker, BitrateController, recommended_bit_rate};
use dm_core::scale::CaptureScaleController;
use dm_core::stream_activity::{capture_interval, effective, holds_frame};
use dm_core::video_limit::VideoSizeLimit;
use dm_protocol::{StreamActivity, StreamPriority, VideoCodec};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/stream-policy.json")).unwrap()
}

fn priority(value: &Value) -> StreamPriority {
    serde_json::from_value(value.clone()).unwrap()
}

fn activity(value: &Value) -> StreamActivity {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn recommended_bit_rates() {
    for item in fixture()["recommendedBitRate"].as_array().unwrap() {
        let codec: VideoCodec = serde_json::from_value(item["codec"].clone()).unwrap();
        let rate = recommended_bit_rate(
            codec,
            item["width"].as_u64().unwrap() as u32,
            item["height"].as_u64().unwrap() as u32,
            item["frameRate"].as_u64().unwrap() as u32,
        );
        assert_eq!(rate, item["expected"].as_i64().unwrap(), "{item}");
    }
}

#[test]
fn bit_rate_maximums() {
    for item in fixture()["bitrateMaximum"].as_array().unwrap() {
        let maximum = BitrateController::maximum(item["recommended"].as_i64().unwrap(), priority(&item["priority"]));
        assert_eq!(maximum, item["expected"].as_i64().unwrap(), "{item}");
    }
}

#[test]
fn bit_rate_scenarios() {
    for scenario in fixture()["bitrate"].as_array().unwrap() {
        let mut controller = BitrateController::new(scenario["maximum"].as_i64().unwrap());
        let rates: Vec<i64> = scenario["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| {
                if let Some(maximum) = step["setMaximum"].as_i64() {
                    controller.set_maximum(maximum);
                } else {
                    controller.update(step["delay"].as_f64());
                }
                controller.bit_rate()
            })
            .collect();
        let expected: Vec<i64> = scenario["expected"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
        assert_eq!(rates, expected, "{}", scenario["name"]);
    }
}

#[test]
fn ack_tracker() {
    // `ackTrackerFrames`: frames with their sizes, refinements as no samples (W-23).
    // `ackTrackerCongestion`: a path slower than the video (M-09); `ackTrackerIdle`: a large frame after a pause.
    for section in ["ackTracker", "ackTrackerFrames", "ackTrackerCongestion", "ackTrackerIdle"] {
        run_ack_tracker(section);
    }
}

fn run_ack_tracker(section: &str) {
    let data = &fixture()[section];
    let mut tracker = AckTracker::new();
    let mut results = Vec::new();
    for op in data["ops"].as_array().unwrap() {
        if let Some(send) = op["send"].as_array() {
            let (sequence, time) = (send[0].as_u64().unwrap() as u32, send[1].as_f64().unwrap());
            match (send.get(2).and_then(|bytes| bytes.as_u64()), send.get(3).and_then(|sample| sample.as_bool())) {
                (None, _) => tracker.did_send(sequence, time),
                (Some(bytes), is_sample) => tracker.did_send_frame(sequence, time, bytes as usize, is_sample.unwrap_or(true)),
            }
        } else if let Some(ack) = op["ack"].as_array() {
            tracker.did_acknowledge(ack[0].as_u64().unwrap() as u32, ack[1].as_f64().unwrap());
        } else if let Some(time) = op["expire"].as_f64() {
            tracker.expire(time);
        } else if let Some(frame_rate) = op["check"].as_u64() {
            results.push(serde_json::json!({
                "unacknowledged": tracker.unacknowledged(),
                "baseRoundTrip": tracker.base_round_trip(),
                "limit": tracker.limit(frame_rate as u32),
                "pathBitsPerSecond": tracker.path_bits_per_second(),
            }));
        } else if let Some(time) = op["takeDelay"].as_f64() {
            results.push(serde_json::json!({ "queueDelay": tracker.take_queue_delay(time) }));
        } else {
            panic!("{section}: unknown op {op}");
        }
    }
    let expected = data["expected"].as_array().unwrap();
    assert_eq!(results.len(), expected.len());
    for (result, want) in results.iter().zip(expected) {
        for (key, value) in want.as_object().unwrap() {
            match (value.as_f64(), result[key].as_f64()) {
                (Some(want), Some(got)) => assert!((want - got).abs() < 1e-9, "{section} {key}: {got} != {want}"),
                _ => assert_eq!(&result[key], value, "{section} {key}"),
            }
        }
    }
}

#[test]
fn capture_scale_scenarios() {
    for scenario in fixture()["captureScale"].as_array().unwrap() {
        let init = &scenario["init"];
        let mut controller = CaptureScaleController::new(
            init["limit"].as_f64().unwrap(),
            priority(&init["priority"]),
            init["frameRate"].as_u64().unwrap() as u32,
        )
        .with_native_scale(init["nativeScale"].as_f64().unwrap_or(1.0));
        assert_eq!(scenario["steps"].as_array().unwrap().len(), scenario["expected"].as_array().unwrap().len(), "one expectation per step");
        for (step, want) in scenario["steps"].as_array().unwrap().iter().zip(scenario["expected"].as_array().unwrap()) {
            let changed = if let Some(set) = step["setLimit"].as_array() {
                controller.set_limit(set[0].as_f64().unwrap(), priority(&set[1]))
            } else {
                let update = step["update"].as_array().unwrap();
                controller.update(update[0].as_f64().unwrap(), update[1].as_f64().unwrap() as u32)
            };
            assert_eq!(controller.scale(), want["scale"].as_f64().unwrap(), "{}: {step}", scenario["name"]);
            assert_eq!(changed, want["changed"].as_bool().unwrap(), "{}: {step}", scenario["name"]);
        }
    }
}

#[test]
fn video_limits() {
    let data = &fixture()["videoLimit"];
    for item in data["valid"].as_array().unwrap() {
        let limit = VideoSizeLimit::new(item["width"].as_i64(), item["height"].as_i64());
        assert_eq!(limit.is_some(), item["expected"].as_bool().unwrap(), "{item}");
    }
    for item in data["limitedFactor"].as_array().unwrap() {
        let size = item["limit"].as_array().unwrap();
        let points = item["size"].as_array().unwrap();
        let limit = VideoSizeLimit::new(size[0].as_i64(), size[1].as_i64()).unwrap();
        let factor =
            limit.limited_factor(item["factor"].as_f64().unwrap(), points[0].as_f64().unwrap(), points[1].as_f64().unwrap());
        assert!((factor - item["expected"].as_f64().unwrap()).abs() < 1e-12, "{item}");
    }
}

#[test]
fn stream_activity() {
    let data = &fixture()["activity"];
    for item in data["effective"].as_array().unwrap() {
        let result = effective(activity(&item["requested"]), item["isMinimized"].as_bool().unwrap());
        assert_eq!(result, activity(&item["expected"]), "{item}");
    }
    for item in data["holdsFrame"].as_array().unwrap() {
        let holds = holds_frame(
            activity(&item["activity"]),
            Duration::from_secs_f64(item["secondsSinceLastSent"].as_f64().unwrap()),
            item["needsKeyFrame"].as_bool().unwrap(),
        );
        assert_eq!(holds, item["expected"].as_bool().unwrap(), "{item}");
    }
    for item in data["captureInterval"].as_array().unwrap() {
        let interval = capture_interval(activity(&item["activity"])).map(|duration| duration.as_secs_f64());
        assert_eq!(interval, item["expected"].as_f64(), "{item}");
    }
}
