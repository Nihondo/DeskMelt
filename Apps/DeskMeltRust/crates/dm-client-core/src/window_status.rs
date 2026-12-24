//! The status shown over one remote window (P-window-status, the same rule as Swift's `WindowStatusRule`). Both sides
//! pass `Tests/Fixtures/client/window-status.json`.

use crate::connection::WindowStatus;

// parity: P-window-status
/// The connection's status (reconnecting, locked, another session) comes first: no input reaches any window then.
/// Otherwise a window the server cannot send input to (`WindowInfo::is_input_blocked`, W-45) says so until the user
/// dismisses the message.
pub fn status(connection: Option<WindowStatus>, is_input_blocked: bool, is_dismissed: bool) -> Option<WindowStatus> {
    if connection.is_some() {
        return connection;
    }
    (is_input_blocked && !is_dismissed).then_some(WindowStatus::InputBlocked)
}

#[cfg(test)]
mod tests {
    use super::status;
    use crate::connection::WindowStatus;

    fn named(name: Option<&str>) -> Option<WindowStatus> {
        match name? {
            "reconnecting" => Some(WindowStatus::Reconnecting),
            "locked" => Some(WindowStatus::Locked),
            "lockedAtServer" => Some(WindowStatus::LockedAtServer),
            "sessionInactive" => Some(WindowStatus::SessionInactive),
            "inputBlocked" => Some(WindowStatus::InputBlocked),
            other => panic!("unknown status {other}"),
        }
    }

    #[test]
    fn the_cases_shared_with_swift_give_the_same_answer() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/window-status.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 20);
        for case in cases {
            let result = status(
                named(case["connection"].as_str()),
                case["isInputBlocked"].as_bool().unwrap(),
                case["isDismissed"].as_bool().unwrap(),
            );
            assert_eq!(result, named(case["status"].as_str()), "{}", case["name"]);
        }
    }
}
