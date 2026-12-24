//! Whether a Mac server's child window (a dialog, a settings window) gets a stage of its own on Android (and the iPad) instead
//! of floating over its window: one with a close button of its own (`WindowInfo::close_button_origin`, a window with a title
//! bar) does; menus, lists, input-method candidates and alerts, which have none, float over the stage that is shown (I-60 /
//! A-65). Decided once, when its stream starts. `DMClient/ChildStage.swift` is the same rule; both pass
//! `Tests/Fixtures/client/child-stage.json`.

use dm_protocol::Point;

// parity: P-child-stage
pub fn is_staged(is_child: bool, is_display: bool, close_button_origin: Option<Point>) -> bool {
    is_child && !is_display && close_button_origin.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of `Tests/Fixtures/client/child-stage.json`, run by the Swift `ChildStageTests` too.
    #[test]
    fn shared_child_stage_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/child-stage.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 5);
        for case in cases {
            let origin = case["closeButtonOrigin"].as_array().map(|o| Point { x: o[0].as_f64().unwrap(), y: o[1].as_f64().unwrap() });
            let got = is_staged(case["isChild"].as_bool().unwrap(), case["isDisplay"].as_bool().unwrap(), origin);
            assert_eq!(got, case["expected"].as_bool().unwrap(), "{}", case["name"]);
        }
    }
}
