//! The status a window of a connection shows for the server's session state (P-session-status, the same rule as
//! Swift's `SessionStatusRule`). Both sides pass `Tests/Fixtures/client/session-status.json`.

use dm_protocol::{RemoteSessionState, WindowInfo};

use crate::connection::WindowStatus;

/// Whether administrator windows and User Account Control prompts of a Windows server take this connection's input (W-136).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElevatedInput {
    /// The PC does not allow it.
    Unavailable,
    /// The PC allows it, and this connection's user has not agreed.
    NeedsConsent,
    Allowed,
}

impl ElevatedInput {
    pub fn new(state: Option<&RemoteSessionState>, has_consent: bool) -> Self {
        match state {
            Some(state) if state.is_elevated_input_allowed == Some(true) => if has_consent { Self::Allowed } else { Self::NeedsConsent },
            _ => Self::Unavailable,
        }
    }
}

// parity: P-session-status
/// No input reaches the server's apps while its session is locked or not on the display. While Windows shows a secure
/// desktop (a User Account Control prompt, W-104), the prompt can be answered only at the PC, unless the PC lets clients do
/// it (W-136): then every window asks for the user's consent first (`has_consent`), and with it the prompt is answered on
/// the entire screen, which shows it. A system dialog that no
/// window shows (M-21) is announced over every window but the entire screen it is on, which shows it (an entire screen of
/// another display does not, P3-3). A Mac server's lock is not shown over an entire screen while the locked session is on
/// the console (M-20): the lock screen is on it, and clicks and keys reach it. `display_window_id` is the entire screen
/// the window shows (its window ID), None for a window.
pub fn status(state: Option<&RemoteSessionState>, supports_unlock: bool, display_window_id: Option<u32>, has_consent: bool) -> Option<WindowStatus> {
    let state = state?;
    let is_display = display_window_id.is_some();
    if !state.accepts_input() {
        if !state.is_screen_locked {
            return Some(WindowStatus::SessionInactive);
        }
        if is_display && supports_unlock && state.is_on_console {
            return None;
        }
        return Some(if supports_unlock { WindowStatus::Locked } else { WindowStatus::LockedAtServer });
    }
    if state.is_secure_desktop_active == Some(true) {
        return match ElevatedInput::new(Some(state), has_consent) {
            ElevatedInput::Unavailable => Some(WindowStatus::SecureDesktopAtServer),
            ElevatedInput::NeedsConsent => Some(WindowStatus::ElevatedPromptConsent),
            ElevatedInput::Allowed => (!is_display).then_some(WindowStatus::ElevatedPromptOnDisplay),
        };
    }
    let dialog = state.system_dialog.as_ref()?;
    (Some(dialog.display_window_id) != display_window_id).then_some(WindowStatus::SystemDialog)
}

/// The entire screen the button of a window's status opens, or `None` for no such button: the screen with the system
/// dialog (M-21), or the main display while the locked session is on the console and the server offers that display
/// (M-20; the lock screen's password field is on the main display), or while a prompt waits there for an answer (W-136).
pub fn display_to_open(status: Option<WindowStatus>, state: Option<&RemoteSessionState>, is_offered: impl Fn(u32) -> bool) -> Option<u32> {
    let state = state?;
    match status? {
        WindowStatus::SystemDialog => state.system_dialog.as_ref().map(|dialog| dialog.display_window_id),
        WindowStatus::Locked => {
            let main = WindowInfo::display_window_id(0);
            (state.is_screen_locked && state.is_on_console && is_offered(main)).then_some(main)
        }
        WindowStatus::ElevatedPromptOnDisplay => {
            let main = WindowInfo::display_window_id(0);
            is_offered(main).then_some(main)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{display_to_open, status};
    use crate::connection::WindowStatus;
    use dm_protocol::RemoteSessionState;

    fn named(name: Option<&str>) -> Option<WindowStatus> {
        match name? {
            "locked" => Some(WindowStatus::Locked),
            "lockedAtServer" => Some(WindowStatus::LockedAtServer),
            "sessionInactive" => Some(WindowStatus::SessionInactive),
            "secureDesktopAtServer" => Some(WindowStatus::SecureDesktopAtServer),
            "systemDialog" => Some(WindowStatus::SystemDialog),
            "elevatedPromptConsent" => Some(WindowStatus::ElevatedPromptConsent),
            "elevatedPromptOnDisplay" => Some(WindowStatus::ElevatedPromptOnDisplay),
            other => panic!("unknown status {other}"),
        }
    }

    #[test]
    fn the_cases_shared_with_swift_give_the_same_answer() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/session-status.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["cases"].as_array().unwrap();
        assert!(cases.len() >= 40);
        for case in cases {
            let state: Option<RemoteSessionState> = serde_json::from_value(case["state"].clone()).unwrap();
            let display = case["displayWindowID"].as_u64().map(|id| u32::try_from(id).unwrap());
            let has_consent = case["hasConsent"].as_bool().unwrap_or(false);
            let result = status(state.as_ref(), case["supportsUnlock"].as_bool().unwrap(), display, has_consent);
            assert_eq!(result, named(case["status"].as_str()), "{}", case["name"]);
        }
    }

    #[test]
    fn the_display_cases_shared_with_swift_open_the_same_screen() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/client/session-status.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let cases = fixture["displayCases"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for case in cases {
            let state: Option<RemoteSessionState> = serde_json::from_value(case["state"].clone()).unwrap();
            let offered: Vec<u32> = serde_json::from_value(case["offered"].clone()).unwrap();
            let opens = display_to_open(named(case["status"].as_str()), state.as_ref(), |id| offered.contains(&id));
            assert_eq!(opens, case["opens"].as_u64().map(|id| id as u32), "{}", case["name"]);
        }
    }
}
