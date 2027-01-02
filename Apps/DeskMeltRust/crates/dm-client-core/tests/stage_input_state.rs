//! `Packages/DeskMeltKit/Tests/Fixtures/stage/stage-input-state.json` (P-stage-input-state), written by the Swift tests
//! `StageInputStateTests`: the iPad's and Android's three buttons do the same.

use dm_client_core::stage_input_state::{buttons, Button, Layout, StageInputState};
use serde_json::{json, Value};

const BUTTONS: [(&str, Button); 4] = [
    ("deviceKeyboard", Button::DeviceKeyboard),
    ("keyboardTrackpad", Button::KeyboardTrackpad),
    ("gamepad", Button::Gamepad),
    ("handheldMode", Button::HandheldMode),
];
const LAYOUTS: [(&str, Layout); 4] =
    [("whole", Layout::Whole), ("split", Layout::Split), ("fold", Layout::Fold), ("controls", Layout::Controls)];

fn name<T: PartialEq>(table: &[(&'static str, T)], value: &T) -> &'static str {
    table.iter().find(|(_, other)| other == value).unwrap().0
}

fn state(value: &Value) -> StageInputState {
    let flag = |name: &str| value[name].as_bool().unwrap();
    StageInputState {
        layout: LAYOUTS.iter().find(|(name, _)| value["layout"] == *name).unwrap().1,
        is_typing: flag("isTyping"),
        shows_gamepad: flag("showsGamepad"),
        returns_to_typing: flag("returnsToTyping"),
    }
}

fn to_json(state: StageInputState) -> Value {
    json!({
        "layout": name(&LAYOUTS, &state.layout), "isTyping": state.is_typing, "showsGamepad": state.shows_gamepad,
        "returnsToTyping": state.returns_to_typing,
    })
}

#[test]
fn every_case_of_the_fixture() {
    let fixture: Value =
        serde_json::from_str(include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/stage/stage-input-state.json")).unwrap();
    for case in fixture["buttons"].as_array().unwrap() {
        let got = buttons(case["hasHalves"].as_bool().unwrap(), case["width"].as_f64().unwrap());
        assert_eq!(json!(got.iter().map(|button| name(&BUTTONS, button)).collect::<Vec<_>>()), case["buttons"], "{case}");
    }
    let cases = fixture["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 28);
    for case in cases {
        let state = state(&case["state"]);
        assert_eq!(name(&BUTTONS, &state.panel()), case["panel"], "{case}");
        let on: Vec<_> = BUTTONS.iter().filter(|(_, button)| state.is_on(*button)).map(|(name, _)| *name).collect();
        assert_eq!(json!(on), case["on"], "{case}");
        for (name, button) in BUTTONS {
            assert_eq!(to_json(state.pressing(button)), case["pressing"][name], "{name} in {:?}", state);
        }
        for (name, layout) in LAYOUTS {
            assert_eq!(to_json(state.moved(layout)), case["moved"][name], "{name} from {:?}", state);
        }
    }
}
