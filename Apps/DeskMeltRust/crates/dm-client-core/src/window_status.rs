//! The status shown over one remote window (P-window-status, the same rule as Swift's `WindowStatusRule`). Both sides
//! pass `Tests/Fixtures/client/window-status.json`.

use crate::connection::WindowStatus;
use crate::session_status::ElevatedInput;

// parity: P-window-status
/// The connection's status (reconnecting, locked, another session) comes first: no input reaches any window then.
/// Otherwise a window the server cannot send input to (`WindowInfo::is_input_blocked`, W-45) says so until the user
/// dismisses the message. Where the PC lets clients control such windows (W-136), the message asks for the user's consent
/// instead, and with it there is none. The OK of the one message says nothing about the other.
pub fn status(
    connection: Option<WindowStatus>,
    is_input_blocked: bool,
    is_notice_dismissed: bool,
    is_consent_postponed: bool,
    elevated: ElevatedInput,
) -> Option<WindowStatus> {
    if connection.is_some() {
        return connection;
    }
    if !is_input_blocked {
        return None;
    }
    match elevated {
        ElevatedInput::Unavailable => (!is_notice_dismissed).then_some(WindowStatus::InputBlocked),
        ElevatedInput::NeedsConsent => (!is_consent_postponed).then_some(WindowStatus::ElevatedWindowConsent),
        ElevatedInput::Allowed => None,
    }
}

#[cfg(test)]
mod tests {
    use super::status;
    use crate::connection::WindowStatus;
    use crate::session_status::ElevatedInput;

    fn named(name: Option<&str>) -> Option<WindowStatus> {
        match name? {
            "reconnecting" => Some(WindowStatus::Reconnecting),
            "locked" => Some(WindowStatus::Locked),
            "lockedAtServer" => Some(WindowStatus::LockedAtServer),
            "sessionInactive" => Some(WindowStatus::SessionInactive),
            "inputBlocked" => Some(WindowStatus::InputBlocked),
            "elevatedWindowConsent" => Some(WindowStatus::ElevatedWindowConsent),
            other => panic!("unknown status {other}"),
        }
    }

    #[test]
    fn the_cases_shared_with_swift_give_the_same_answer() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/window-status.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 28);
        for case in cases {
            let result = status(
                named(case["connection"].as_str()),
                case["isInputBlocked"].as_bool().unwrap(),
                case["isNoticeDismissed"].as_bool().unwrap(),
                case["isConsentPostponed"].as_bool() == Some(true),
                match case["elevatedInput"].as_str() {
                    None => ElevatedInput::Unavailable,
                    Some("needsConsent") => ElevatedInput::NeedsConsent,
                    Some("allowed") => ElevatedInput::Allowed,
                    Some(other) => panic!("unknown elevated input {other}"),
                },
            );
            assert_eq!(result, named(case["status"].as_str()), "{}", case["name"]);
        }
    }
}
