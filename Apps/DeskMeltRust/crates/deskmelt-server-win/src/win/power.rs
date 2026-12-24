//! The power lease lives on its own thread. Idle activity is permitted only on a confirmed, unlocked interactive
//! desktop; it never changes Windows policy, dismisses a screen saver or attempts to unlock a secure desktop.

use std::sync::{Weak, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, DESKTOP_READOBJECTS, GetUserObjectInformationW, OpenInputDesktop, UOI_NAME};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, INPUT, INPUT_0, INPUT_MOUSE, LASTINPUTINFO, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput,
    VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetGUIThreadInfo, SPI_GETBLOCKSENDINPUTRESETS, SPI_GETSCREENSAVEACTIVE, SPI_GETSCREENSAVERRUNNING,
    SPI_GETSCREENSAVETIMEOUT, SYSTEM_PARAMETERS_INFO_ACTION, SystemParametersInfoW,
};
use windows::core::BOOL;

use crate::power::{self, Backend, Lease, Request};
use crate::server::Server;

pub struct Guard {
    stop: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}

/// Start after listening succeeds; dropping the guard releases the request on the owning worker before exit.
pub fn start(server: Weak<Server>) -> std::io::Result<Guard> {
    let (stop, receiver) = mpsc::channel();
    let thread = thread::Builder::new().name("power-prevention".into()).spawn(move || {
        let started = Instant::now();
        let mut lease = Lease::new(NativeBackend { server: server.clone(), power_failed: false, activity_failed: false });
        loop {
            let Some(server) = server.upgrade() else { break };
            let has_authenticated_clients = server.has_authenticated_clients();
            let keeps_unlocked = server.settings.read().unwrap().keeps_screen_unlocked;
            drop(server);
            let sample = if has_authenticated_clients || keeps_unlocked { activity_sample() } else { None };
            let (idle, interval) = sample.unwrap_or((Duration::ZERO, power::DEFAULT_ACTIVITY_INTERVAL));
            lease.update(Request { has_authenticated_clients, keeps_unlocked, can_reset_idle: sample.is_some(), idle,
                activity_interval: interval }, started.elapsed());
            if receiver.recv_timeout(Duration::from_secs(1)) != Err(mpsc::RecvTimeoutError::Timeout) { break; }
        }
        // Lease drops here, on the thread that set ES_CONTINUOUS.
    })?;
    Ok(Guard { stop, thread: Some(thread) })
}

struct NativeBackend {
    server: Weak<Server>,
    power_failed: bool,
    activity_failed: bool,
}

impl Backend for NativeBackend {
    fn set_required(&mut self, required: bool) -> bool {
        let flags = if required { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
        let succeeded = unsafe { SetThreadExecutionState(flags) }.0 != 0;
        report(&mut self.power_failed, succeeded, "power request");
        succeeded
    }

    fn declare_activity(&mut self) -> bool {
        // Recheck demand and all desktop/input-policy guards immediately before the only synthetic input call.
        let wanted = self.server.upgrade().is_some_and(|server| {
            server.has_authenticated_clients() || server.settings.read().unwrap().keeps_screen_unlocked
        });
        if !wanted || !activity_sample().is_some_and(|(idle, interval)| idle >= interval) { return false; }
        let succeeded = unsafe { SendInput(&[activity_input()], size_of::<INPUT>() as i32) } == 1;
        report(&mut self.activity_failed, succeeded, "idle activity");
        succeeded
    }
}

fn report(failed: &mut bool, succeeded: bool, operation: &str) {
    if !succeeded && !*failed { crate::log!("{operation} failed; it will be retried while requested"); }
    if succeeded && *failed { crate::log!("{operation} recovered"); }
    *failed = !succeeded;
}

fn activity_input() -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT {
        dx: 0, dy: 0, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0,
    } } }
}

fn flag(action: SYSTEM_PARAMETERS_INFO_ACTION) -> Option<bool> {
    let mut value = BOOL(0);
    unsafe { SystemParametersInfoW(action, 0, Some((&mut value as *mut BOOL).cast()), Default::default()) }.ok()?;
    Some(value.as_bool())
}

fn is_default_input_desktop() -> bool {
    let Ok(desktop) = (unsafe { OpenInputDesktop(Default::default(), false, DESKTOP_READOBJECTS) }) else { return false };
    let mut name = [0u16; 256];
    let result = unsafe { GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()),
        size_of_val(&name) as u32, None) };
    let _ = unsafe { CloseDesktop(desktop) };
    let length = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    result.is_ok() && String::from_utf16_lossy(&name[..length]).eq_ignore_ascii_case("Default")
}

fn activity_sample() -> Option<(Duration, Duration)> {
    let mut session = 0;
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }.ok()?;
    if session == 0 { return None; }
    let state = super::session_state::query()?;
    if !state.accepts_input() || !is_default_input_desktop()
        || flag(SPI_GETBLOCKSENDINPUTRESETS)? || flag(SPI_GETSCREENSAVERRUNNING)?
    { return None; }
    if [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2].iter().any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0) {
        return None;
    }
    let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(0, &mut gui) }.ok()?;
    if !gui.hwndCapture.is_invalid() { return None; }
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() { return None; }
    let idle = power::idle_duration(unsafe { GetTickCount64() } as u32, last.dwTime)?;
    let timeout = if flag(SPI_GETSCREENSAVEACTIVE)? {
        let mut seconds = 0u32;
        unsafe { SystemParametersInfoW(SPI_GETSCREENSAVETIMEOUT, 0, Some((&mut seconds as *mut u32).cast()), Default::default()) }.ok()?;
        Some(Duration::from_secs(u64::from(seconds)))
    } else { None };
    Some((idle, power::activity_interval(timeout)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_activity_payload_has_zero_motion_and_no_button_key_absolute_or_wheel_input() {
        let input = activity_input();
        assert_eq!(input.r#type, INPUT_MOUSE);
        let mouse = unsafe { input.Anonymous.mi };
        assert_eq!((mouse.dx, mouse.dy, mouse.mouseData, mouse.time, mouse.dwExtraInfo), (0, 0, 0, 0, 0));
        assert_eq!(mouse.dwFlags, MOUSEEVENTF_MOVE);
    }
}
