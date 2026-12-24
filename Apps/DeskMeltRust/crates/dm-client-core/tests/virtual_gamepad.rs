//! `Packages/DeskMeltKit/Tests/Fixtures/input/virtual-gamepad-layout.json` (P-virtual-gamepad), written by the Swift tests
//! `VirtualGamepadLayoutFixtureTests`.

use dm_client_core::virtual_gamepad::{
    self as layout, Control, GAP, Group, Press, Rect, SHOULDER_HEIGHT, STICK_DEAD_ZONE, STICK_SCALE,
};
use serde_json::Value;

/// Swift keeps a stick value as a `Float`.
const STICK_TOLERANCE: f64 = 1e-5;

fn fixture() -> Value {
    serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/input/virtual-gamepad-layout.json")).unwrap()
}

fn group(value: &Value) -> Group {
    match value.as_str().unwrap() {
        "left" => Group::Left,
        _ => Group::Right,
    }
}

fn point(value: &Value) -> (f64, f64) {
    (value[0].as_f64().unwrap(), value[1].as_f64().unwrap())
}

fn rect(value: &Value) -> Rect {
    Rect { x: value[0].as_f64().unwrap(), y: value[1].as_f64().unwrap(), width: value[2].as_f64().unwrap(), height: value[3].as_f64().unwrap() }
}

fn control(value: &Value) -> Control {
    match value["control"].as_str().unwrap() {
        "button" => Control::Button(value["buttons"].as_u64().unwrap() as u32),
        "leftTrigger" => Control::LeftTrigger,
        "rightTrigger" => Control::RightTrigger,
        "dpad" => Control::Dpad,
        "leftStick" => Control::LeftStick,
        "rightStick" => Control::RightStick,
        other => panic!("unknown control {other}"),
    }
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

/// `state` in `gamepad-merge.json`'s units, as what the touch presses.
fn assert_press(press: Press, state: &Value, context: &str) {
    assert_eq!(press.buttons, state["buttons"].as_u64().unwrap() as u32, "{context}: buttons");
    assert_eq!(press.is_left_trigger, state["leftTrigger"].as_f64().unwrap() > 0.0, "{context}: left trigger");
    assert_eq!(press.is_right_trigger, state["rightTrigger"].as_f64().unwrap() > 0.0, "{context}: right trigger");
    for (actual, expected, name) in [(press.left_stick, &state["leftStick"], "left stick"), (press.right_stick, &state["rightStick"], "right stick")] {
        let expected = point(expected);
        assert!(close(actual.0, expected.0, STICK_TOLERANCE) && close(actual.1, expected.1, STICK_TOLERANCE), "{context}: {name} {actual:?} != {expected:?}");
    }
}

#[test]
fn the_constants_and_the_elements_are_swifts() {
    let fixture = fixture();
    assert_eq!(fixture["shoulderHeight"].as_f64(), Some(SHOULDER_HEIGHT));
    assert_eq!(fixture["gap"].as_f64(), Some(GAP));
    assert!(close(fixture["stickScale"].as_f64().unwrap(), STICK_SCALE, 1e-12));
    assert!(close(fixture["stickDeadZone"].as_f64().unwrap(), STICK_DEAD_ZONE, 1e-12));
    for entry in fixture["layouts"].as_array().unwrap() {
        let unit = entry["unit"].as_f64().unwrap();
        assert!(close(entry["width"].as_f64().unwrap(), layout::width(unit), 1e-9));
        assert!(close(entry["height"].as_f64().unwrap(), layout::height(unit), 1e-9));
        for (name, group) in [("left", Group::Left), ("right", Group::Right)] {
            let expected = entry["groups"][name].as_array().unwrap();
            let actual = layout::elements(group, unit);
            assert_eq!(actual.len(), expected.len(), "{name} at {unit}");
            for (element, swift) in actual.iter().zip(expected) {
                let context = format!("{name} {} at {unit}", element.label);
                assert_eq!(element.label, swift["label"].as_str().unwrap(), "{context}");
                assert_eq!(element.control, control(swift), "{context}");
                assert_eq!(element.is_round, swift["isRound"].as_bool().unwrap(), "{context}");
                let frame = rect(&swift["frame"]);
                assert!(
                    close(element.frame.x, frame.x, 1e-9)
                        && close(element.frame.y, frame.y, 1e-9)
                        && close(element.frame.width, frame.width, 1e-9)
                        && close(element.frame.height, frame.height, 1e-9),
                    "{context}: {:?} != {frame:?}",
                    element.frame
                );
            }
        }
    }
}

#[test]
fn a_touch_presses_what_it_presses_in_swift() {
    let fixture = fixture();
    let presses = fixture["presses"].as_array().unwrap();
    assert!(!presses.is_empty());
    for case in presses {
        let (group, unit, at) = (group(&case["group"]), case["unit"].as_f64().unwrap(), point(&case["point"]));
        assert_press(layout::press_at(at, group, unit), &case["state"], &format!("{:?} {at:?} at {unit}", group));
    }
}

#[test]
fn a_stick_is_pushed_as_far_as_in_swift() {
    let fixture = fixture();
    for case in fixture["stickValues"].as_array().unwrap() {
        let (frame, at, expected) = (rect(&case["frame"]), point(&case["point"]), point(&case["value"]));
        let value = layout::stick_value(at, frame);
        assert!(close(value.0, expected.0, STICK_TOLERANCE) && close(value.1, expected.1, STICK_TOLERANCE), "{at:?}: {value:?} != {expected:?}");
    }
}
