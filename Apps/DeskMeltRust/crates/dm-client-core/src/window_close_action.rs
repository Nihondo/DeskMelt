//! What a window's close button does on every client (`DMClient/WindowCloseAction.swift`): the Close Button setting, except
//! that a forced close (Alt held on the Windows client, the Option key on the Mac, touch and hold on Android and the iPad,
//! "Close on Remote" in a menu) always closes the remote window, and a window that cannot be reached now (reconnecting,
//! locked) only stops being viewed. Both pass `Tests/Fixtures/client/window-close-action.json`.
use crate::settings::CloseButtonAction;

// parity: P-window-close-action
pub fn resolve(requested: CloseButtonAction, reachable: bool, forced: bool) -> CloseButtonAction {
    match (reachable, forced) {
        (false, _) => CloseButtonAction::StopViewing,
        (true, true) => CloseButtonAction::CloseRemote,
        (true, false) => requested,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(name: &str) -> CloseButtonAction {
        match name {
            "stopViewing" => CloseButtonAction::StopViewing,
            "closeRemote" => CloseButtonAction::CloseRemote,
            other => panic!("unknown action {other}"),
        }
    }

    /// The cases of `Tests/Fixtures/client/window-close-action.json`, run by the Swift `WindowCloseActionTests` too.
    #[test]
    fn shared_close_action_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/window-close-action.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 8);
        for case in cases {
            let got = resolve(action(case["requested"].as_str().unwrap()), case["reachable"].as_bool().unwrap(), case["forced"].as_bool().unwrap());
            assert_eq!(got, action(case["expected"].as_str().unwrap()), "{}", case["name"]);
        }
    }
}
