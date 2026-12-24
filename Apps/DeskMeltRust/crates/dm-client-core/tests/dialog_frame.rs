//! `Packages/DeskMeltKit/Tests/Fixtures/stage/dialog-frame.json` (P-dialog-frame), shared with the Swift tests
//! `DialogFrameFixtureTests`: a dialog is placed over its parent's picture the same on the iPad and on Android.

use dm_client_core::dialog_frame::place;
use dm_client_core::viewport::Frame;
use serde_json::Value;

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

#[test]
fn every_case_of_the_fixture() {
    let fixture: Value = serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/stage/dialog-frame.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() >= 8);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let shown = &case["shown"];
        let frame = place(
            number(&case["parentWidth"]),
            number(&case["offsetX"]),
            number(&case["offsetY"]),
            number(&case["width"]),
            number(&case["height"]),
            Frame::new(number(&shown["x"]), number(&shown["y"]), number(&shown["width"]), 0.0),
            number(&case["spaceWidth"]),
            number(&case["spaceHeight"]),
        );
        match case["frame"].as_object() {
            Some(expected) => {
                let want = Frame::new(number(&expected["x"]), number(&expected["y"]), number(&expected["width"]), number(&expected["height"]));
                assert_eq!(frame, Some(want), "{name}");
            }
            None => assert_eq!(frame, None, "{name}"),
        }
    }
}
