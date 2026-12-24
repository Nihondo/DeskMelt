//! Whether this Windows session is locked or not connected (`SessionMonitor` on the Mac). A locked session shows the
//! secure desktop, which injected input does not reach; a disconnected one (an RDP session left open) has no display.

use dm_protocol::RemoteSessionState;
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, DESKTOP_READOBJECTS, OpenInputDesktop};
use windows::Win32::System::RemoteDesktop::{
    ProcessIdToSessionId, WTSActive, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::core::PWSTR;

/// `WTS_SESSIONSTATE_LOCK` in `WTSINFOEX_LEVEL1_W.SessionFlags`.
const SESSION_LOCKED: i32 = 0;

/// Unknown answers count as unlocked and connected, so that input is not held back for nothing.
pub fn current() -> RemoteSessionState {
    query().unwrap_or(RemoteSessionState {
        is_screen_locked: false,
        is_on_console: true,
        is_secure_input_active: None,
        is_secure_desktop_active: None,
        system_dialog: None,
    })
}

/// A confirmed state for idle prevention. Unlike the wire status's historical fallback, unknown must suppress input.
pub fn query() -> Option<RemoteSessionState> {
    let mut session = 0u32;
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }.is_err() {
        return None;
    }
    let mut buffer = PWSTR::null();
    let mut length = 0u32;
    if unsafe { WTSQuerySessionInformationW(None, session, WTSSessionInfoEx, &mut buffer, &mut length) }.is_err()
        || buffer.is_null()
    {
        if !buffer.is_null() { unsafe { WTSFreeMemory(buffer.0 as *mut _) }; }
        return None;
    }
    if length < size_of::<WTSINFOEXW>() as u32 {
        unsafe { WTSFreeMemory(buffer.0 as *mut _) };
        return None;
    }
    let info = unsafe { &*(buffer.0 as *const WTSINFOEXW) };
    if info.Level != 1 {
        unsafe { WTSFreeMemory(buffer.0 as *mut _) };
        return None;
    }
    let level1 = unsafe { info.Data.WTSInfoExLevel1 };
    unsafe { WTSFreeMemory(buffer.0 as *mut _) };
    if ![0, 1].contains(&level1.SessionFlags) { return None; }
    Some(RemoteSessionState {
        is_screen_locked: level1.SessionFlags == SESSION_LOCKED,
        // "On the console" on the Mac means the user's session has the display; here, that the session is connected
        // (at the PC itself or over Remote Desktop).
        is_on_console: level1.SessionState == WTSActive,
        // Secure Event Input is a macOS concept.
        is_secure_input_active: None,
        is_secure_desktop_active: (level1.SessionFlags != SESSION_LOCKED && level1.SessionState == WTSActive
            && is_secure_desktop_shown())
        .then_some(true),
        system_dialog: None,
    })
}

/// Whether Windows shows a secure desktop (a User Account Control prompt) instead of the user's: a process of the user
/// cannot open the input desktop then (ERROR_ACCESS_DENIED), while it opens "Default" otherwise (W-104, measured on
/// windows-pc). The lock screen does the same, so callers ask only in an unlocked session.
fn is_secure_desktop_shown() -> bool {
    match unsafe { OpenInputDesktop(Default::default(), false, DESKTOP_READOBJECTS) } {
        Ok(desktop) => {
            let _ = unsafe { CloseDesktop(desktop) };
            false
        }
        Err(error) => error.code() == E_ACCESSDENIED,
    }
}
