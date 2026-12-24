//! Decodes and re-encodes the golden files written by `ProtocolFixtureTests` (Swift). After a protocol change, rewrite
//! them on the Swift side (`DM_UPDATE_FIXTURES=1 swift test --filter ProtocolFixtureTests`) and update this crate until
//! these tests pass.

use std::fs;
use std::path::PathBuf;

use dm_protocol::{ControlMessage, HEADER_SIZE, WireMessage, decode, encode, parse_header};
use serde_json::Value;

fn fixtures(folder: &str) -> Vec<(String, PathBuf)> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../Packages/DeskMeltKit/Tests/Fixtures/protocol")
        .join(folder);
    let mut files: Vec<_> = fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("{}: {error}", directory.display()))
        .map(|entry| entry.unwrap().path())
        .map(|path| (path.file_stem().unwrap().to_string_lossy().into_owned(), path))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no fixtures in {}", directory.display());
    files
}

/// JSON equality where `960` and `960.0` are the same number (Swift writes whole doubles without a fraction), while
/// integers beyond 2^53 are compared exactly.
fn same_json(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => match (a.as_i128(), b.as_i128()) {
            (Some(a), Some(b)) => a == b,
            _ => a.as_f64() == b.as_f64(),
        },
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_json(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(key, value)| b.get(key).is_some_and(|other| same_json(value, other)))
        }
        _ => a == b,
    }
}

#[test]
fn control_messages_round_trip() {
    for (name, path) in fixtures("control") {
        let text = fs::read_to_string(&path).unwrap();
        let message: ControlMessage =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{name}: cannot decode: {error}"));
        let encoded = serde_json::to_value(&message).unwrap();
        let expected: Value = serde_json::from_str(&text).unwrap();
        assert!(same_json(&encoded, &expected), "{name}: re-encoded as\n{encoded:#}\nexpected\n{expected:#}");
    }
}

#[test]
fn control_messages_frame() {
    for (name, path) in fixtures("control") {
        let message: ControlMessage = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let frame = encode(&WireMessage::Control(message.clone())).unwrap();
        let (kind, length) = parse_header(&frame[..HEADER_SIZE]).unwrap();
        assert_eq!(length, frame.len() - HEADER_SIZE, "{name}");
        assert_eq!(decode(kind, &frame[HEADER_SIZE..]).unwrap(), WireMessage::Control(message), "{name}");
    }
}

#[test]
fn binary_packets_round_trip() {
    for (name, path) in fixtures("binary") {
        let hex: String = fs::read_to_string(&path).unwrap().split_whitespace().collect();
        let frame: Vec<u8> =
            (0..hex.len()).step_by(2).map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap()).collect();
        let (kind, length) = parse_header(&frame[..HEADER_SIZE]).unwrap();
        assert_eq!(length, frame.len() - HEADER_SIZE, "{name}");
        let message = decode(kind, &frame[HEADER_SIZE..]).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(encode(&message).unwrap(), frame, "{name}");
    }
}

#[test]
fn close_bounds_are_optional_and_future_window_fields_are_ignored() {
    let mut json: Value = serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/protocol/control/streamStarted-closeBounds.json")).unwrap();
    json["streamStarted"]["_0"]["window"]["futureWindowField"] = Value::Bool(true);
    let modern: ControlMessage = serde_json::from_value(json.clone()).unwrap();
    let ControlMessage::StreamStarted { value } = modern else { panic!("stream expected") };
    assert!(value.window.close_button_bounds.is_some());
    json["streamStarted"]["_0"]["window"].as_object_mut().unwrap().remove("closeButtonBounds");
    let ControlMessage::StreamStarted { value } = serde_json::from_value(json).unwrap() else { panic!("stream expected") };
    assert!(value.window.close_button_bounds.is_none());
}
