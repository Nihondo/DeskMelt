//! The cases of `Packages/DeskMeltKit/Tests/Fixtures/server/silence.json` (P-server-silence), shared with the Swift tests
//! `ServerSilenceFixtureTests`.

use std::time::Duration;

use dm_core::server_silence::{SILENCE_LIMIT, is_too_long};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/silence.json")).unwrap()
}

#[test]
fn the_cases_shared_with_swift() {
    let fixture = fixture();
    assert_eq!(SILENCE_LIMIT.as_secs_f64(), fixture["limitSeconds"].as_f64().unwrap());
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for item in cases {
        let silent = Duration::from_secs_f64(item["silentSeconds"].as_f64().unwrap());
        assert_eq!(is_too_long(silent), item["closes"].as_bool().unwrap(), "{item}");
    }
}
