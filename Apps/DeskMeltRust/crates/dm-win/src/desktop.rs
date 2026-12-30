//! What a Windows session shows: whether it is locked, and which desktop takes input (the user's, or the secure one of a User
//! Account Control prompt, the lock screen and Ctrl+Alt+Del).

use windows::Win32::Foundation::{E_ACCESSDENIED, HANDLE};
use windows::Win32::System::RemoteDesktop::{
    WTSActive, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW, HDESK, OpenInputDesktop, UOI_NAME,
};
use windows::core::PWSTR;

/// `WTS_SESSIONSTATE_LOCK` and `WTS_SESSIONSTATE_UNLOCK` in `WTSINFOEX_LEVEL1_W.SessionFlags`.
const SESSION_LOCKED: i32 = 0;
const SESSION_UNLOCKED: i32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub is_locked: bool,
    /// At the PC itself or over Remote Desktop.
    pub is_connected: bool,
}

/// None when Windows does not say.
pub fn session_info(session: u32) -> Option<SessionInfo> {
    let mut buffer = PWSTR::null();
    let mut length = 0u32;
    let answer = unsafe { WTSQuerySessionInformationW(None, session, WTSSessionInfoEx, &mut buffer, &mut length) };
    if buffer.is_null() {
        return None;
    }
    let info = (answer.is_ok() && length >= size_of::<WTSINFOEXW>() as u32)
        .then(|| unsafe { &*(buffer.0 as *const WTSINFOEXW) })
        .filter(|info| info.Level == 1)
        .map(|info| unsafe { info.Data.WTSInfoExLevel1 })
        .filter(|level1| [SESSION_LOCKED, SESSION_UNLOCKED].contains(&level1.SessionFlags))
        .map(|level1| SessionInfo {
            is_locked: level1.SessionFlags == SESSION_LOCKED,
            is_connected: level1.SessionState == WTSActive,
        });
    unsafe { WTSFreeMemory(buffer.0 as *mut _) };
    info
}

/// The desktop that takes input now, closed with its value.
pub struct InputDesktop(pub HDESK);

impl InputDesktop {
    pub fn open(access: DESKTOP_ACCESS_FLAGS) -> windows::core::Result<Self> {
        unsafe { OpenInputDesktop(Default::default(), false, access) }.map(Self)
    }

    /// "Default", or "Winlogon" for the secure one. Empty when Windows does not say.
    pub fn name(&self) -> String {
        let mut buffer = [0u16; 64];
        let size = size_of_val(&buffer) as u32;
        let read =
            unsafe { GetUserObjectInformationW(HANDLE(self.0.0), UOI_NAME, Some(buffer.as_mut_ptr().cast()), size, None) };
        let length = buffer.iter().position(|&unit| unit == 0).unwrap_or(0);
        if read.is_ok() { String::from_utf16_lossy(&buffer[..length]) } else { String::new() }
    }
}

impl Drop for InputDesktop {
    fn drop(&mut self) {
        let _ = unsafe { CloseDesktop(self.0) };
    }
}

/// Whether Windows shows a secure desktop (a User Account Control prompt) instead of the user's: a process of the user
/// cannot open the input desktop then (ERROR_ACCESS_DENIED), while it opens "Default" otherwise (W-104, measured on
/// windows-pc). The lock screen does the same.
pub fn is_secure_desktop_shown() -> bool {
    InputDesktop::open(DESKTOP_READOBJECTS).err().is_some_and(|error| error.code() == E_ACCESSDENIED)
}
