//! Whether this Windows session is locked or not connected (`SessionMonitor` on the Mac). A locked session shows the
//! secure desktop, which injected input does not reach; a disconnected one (an RDP session left open) has no display.

use dm_protocol::RemoteSessionState;
use dm_win::desktop::{is_secure_desktop_shown, session_info};
use dm_win::elevated_input::current_session;

/// Unknown answers count as unlocked and connected, so that input is not held back for nothing.
pub fn current() -> RemoteSessionState {
    query().unwrap_or(RemoteSessionState {
        is_screen_locked: false,
        is_on_console: true,
        is_secure_input_active: None,
        is_secure_desktop_active: None,
        system_dialog: None,
        is_elevated_input_allowed: None,
    })
}

/// A confirmed state for idle prevention. Unlike the wire status's historical fallback, unknown must suppress input.
pub fn query() -> Option<RemoteSessionState> {
    let info = session_info(current_session()?)?;
    Some(RemoteSessionState {
        is_screen_locked: info.is_locked,
        // "On the console" on the Mac means the user's session has the display; here, that the session is connected
        // (at the PC itself or over Remote Desktop).
        is_on_console: info.is_connected,
        // Secure Event Input is a macOS concept.
        is_secure_input_active: None,
        // The lock screen is on the secure desktop too: asked only in an unlocked session.
        is_secure_desktop_active: (!info.is_locked && info.is_connected && is_secure_desktop_shown()).then_some(true),
        system_dialog: None,
        is_elevated_input_allowed: None,
    })
}
