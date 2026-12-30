//! The cases of `Tests/Fixtures/server/session-state.json`, run by the Swift `SessionStateFixtureTests` too
//! (P-accepts-input).

use dm_protocol::RemoteSessionState;
use serde_json::Value;

#[test]
fn shared_cases() {
    let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/session-state.json");
    let fixture: Value = serde_json::from_str(text).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 5);
    for item in cases {
        let state = RemoteSessionState {
            is_screen_locked: item["isScreenLocked"].as_bool().unwrap(),
            is_on_console: item["isOnConsole"].as_bool().unwrap(),
            is_secure_input_active: item["isSecureInputActive"].as_bool(),
            is_secure_desktop_active: None,
            system_dialog: None,
            is_elevated_input_allowed: None,
        };
        assert_eq!(state.accepts_input(), item["acceptsInput"].as_bool().unwrap(), "{item}");
    }
}
