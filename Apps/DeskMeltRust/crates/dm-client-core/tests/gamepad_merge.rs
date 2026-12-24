//! `Packages/DeskMeltKit/Tests/Fixtures/input/gamepad-merge.json` (P-gamepad-merge), shared with the Swift tests
//! `GamepadMergeFixtureTests`.

use dm_client_core::gamepad_channel::GamepadValues;
use dm_client_core::gamepad_merge::merged;
use serde_json::Value;

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

fn axis(value: &Value) -> i16 {
    (number(value) * 32767.0).round() as i16
}

fn trigger(value: &Value) -> u16 {
    (number(value) * 65535.0).round() as u16
}

fn values(fields: &Value) -> GamepadValues {
    GamepadValues {
        buttons: fields["buttons"].as_u64().unwrap_or(0) as u32,
        left_trigger: trigger(&fields["leftTrigger"]),
        right_trigger: trigger(&fields["rightTrigger"]),
        left_stick_x: axis(&fields["leftStick"][0]),
        left_stick_y: axis(&fields["leftStick"][1]),
        right_stick_x: axis(&fields["rightStick"][0]),
        right_stick_y: axis(&fields["rightStick"][1]),
    }
}

#[test]
fn the_cases_shared_with_swift() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/gamepad-merge.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let sources = case["sources"].as_array().unwrap().iter().map(values);
        assert_eq!(merged(sources), values(&case["expected"]), "{}", case["name"]);
    }
}
