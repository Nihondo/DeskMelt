//! `Packages/DeskMeltKit/Tests/Fixtures/input/virtual-gamepad-touches.json` (P-virtual-gamepad-touches), written by the
//! Swift tests `VirtualGamepadTouchesFixtureTests`.

use dm_client_core::virtual_gamepad::Group;
use dm_client_core::virtual_gamepad_touches::{STICK_DOUBLE_TAP_INTERVAL, STICK_TAP_DURATION, VirtualGamepadTouches};
use serde_json::Value;

/// Swift keeps a stick value as a `Float`.
const STICK_TOLERANCE: f64 = 1e-5;

fn pair(value: &Value) -> (f64, f64) {
    (value[0].as_f64().unwrap(), value[1].as_f64().unwrap())
}

#[test]
fn the_scenarios_shared_with_swift() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/virtual-gamepad-touches.json"
    ))
    .unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    assert_eq!(fixture["stickTapDuration"].as_f64(), Some(STICK_TAP_DURATION));
    assert_eq!(fixture["stickDoubleTapInterval"].as_f64(), Some(STICK_DOUBLE_TAP_INTERVAL));
    for case in cases {
        let group = if case["group"] == "left" { Group::Left } else { Group::Right };
        let mut touches = VirtualGamepadTouches::new(group, case["unit"].as_f64().unwrap());
        for (index, step) in case["steps"].as_array().unwrap().iter().enumerate() {
            let id = step["id"].as_u64().unwrap_or(0);
            let time = step["time"].as_f64();
            match step["op"].as_str().unwrap() {
                "began" => touches.began(id, pair(&step["point"]), time.unwrap()),
                "moved" => touches.moved(id, pair(&step["point"]), time.unwrap()),
                "ended" => touches.ended(id, Some(time.unwrap())),
                "cancelled" => touches.ended(id, None),
                "reset" => touches.reset(),
                other => panic!("unknown step {other}"),
            }
            let (press, state) = (touches.press(), &step["state"]);
            let context = format!("{} step {index}", case["name"]);
            assert_eq!(press.buttons, state["buttons"].as_u64().unwrap() as u32, "{context}: buttons");
            assert_eq!(press.is_left_trigger, state["leftTrigger"].as_f64().unwrap() > 0.0, "{context}: left trigger");
            assert_eq!(press.is_right_trigger, state["rightTrigger"].as_f64().unwrap() > 0.0, "{context}: right trigger");
            for (actual, expected) in [(press.left_stick, pair(&state["leftStick"])), (press.right_stick, pair(&state["rightStick"]))] {
                assert!(
                    (actual.0 - expected.0).abs() <= STICK_TOLERANCE && (actual.1 - expected.1).abs() <= STICK_TOLERANCE,
                    "{context}: stick {actual:?} != {expected:?}"
                );
            }
        }
    }
}
