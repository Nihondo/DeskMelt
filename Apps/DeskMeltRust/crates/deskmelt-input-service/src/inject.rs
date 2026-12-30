//! Putting events into the desktop they are meant for, after a look at what Windows shows (`elevated_ipc::may_inject`): the
//! user's desktop, or the secure one while a User Account Control prompt is on it.

use std::path::Path;
use std::thread;

use dm_core::elevated_ipc::{Desktop, Response, Scene, may_inject};
use dm_win::desktop::{InputDesktop, session_info};
use dm_win::input;
use dm_win::pipe::Owned;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError, HWND, LPARAM, POINT, SetLastError, WIN32_ERROR};
use windows::Win32::System::StationsAndDesktops::{DESKTOP_ACCESS_FLAGS, EnumDesktopWindows, GetThreadDesktop, SetThreadDesktop};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, IsWindowVisible, SM_CXSCREEN, SM_CXVIRTUALSCREEN,
    SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WindowFromPoint,
};
use windows::core::{BOOL, PWSTR};

/// `MAXIMUM_ALLOWED`: what SYSTEM may do with the desktop.
const MAXIMUM_ALLOWED: DESKTOP_ACCESS_FLAGS = DESKTOP_ACCESS_FLAGS(0x0200_0000);
/// Windows' program that shows the prompts, in System32.
const PROMPT_EXE: &str = "consent.exe";

/// The answer, and the process of the prompt that took the input.
pub fn inject(desktop: Desktop, inputs: &[INPUT], session: u32) -> (Response, Option<u32>) {
    match desktop {
        Desktop::User => (on_user_desktop(inputs), None),
        // A thread of its own, without windows: only such a thread can move to another desktop, and it ends there.
        Desktop::Secure => {
            thread::scope(|scope| scope.spawn(|| on_secure_desktop(inputs, session)).join())
                .ok()
                .flatten()
                .map_or((refused(), None), |(answer, prompt)| (answer, Some(prompt)))
        }
    }
}

/// As Windows answers itself when its secure desktop is shown.
fn refused() -> Response {
    Response::Injected { count: 0, error: ERROR_ACCESS_DENIED.0 }
}

fn send(inputs: &[INPUT]) -> Response {
    unsafe { SetLastError(WIN32_ERROR(0)) };
    let count = input::send(inputs);
    let error = if (count as usize) < inputs.len() { unsafe { GetLastError() }.0 } else { 0 };
    Response::Injected { count, error }
}

fn on_user_desktop(inputs: &[INPUT]) -> Response {
    let Ok(desktop) = InputDesktop::open(MAXIMUM_ALLOWED) else { return refused() };
    let front = unsafe { GetForegroundWindow() };
    let pressed = pressed_points(inputs, input::cursor(), to_pixels);
    let has_consent_prompt = is_prompt(front)
        || pressed.into_iter().any(|(x, y)| is_prompt(unsafe { WindowFromPoint(POINT { x, y }) }));
    let name = desktop.name();
    let scene = Scene { desktop: &name, is_session_locked: false, has_consent_prompt };
    if may_inject(Desktop::User, scene) { send(inputs) } else { refused() }
}

/// `None` when nothing may go there.
fn on_secure_desktop(inputs: &[INPUT], session: u32) -> Option<(Response, u32)> {
    let desktop = InputDesktop::open(MAXIMUM_ALLOWED).ok()?;
    let name = desktop.name();
    let prompt = visible_prompt(&desktop);
    let scene = Scene {
        desktop: &name,
        // Not known: as if it were.
        is_session_locked: session_info(session).is_none_or(|info| info.is_locked),
        has_consent_prompt: prompt.is_some(),
    };
    let own = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.ok()?;
    if !may_inject(Desktop::Secure, scene) || unsafe { SetThreadDesktop(desktop.0) }.is_err() {
        return None;
    }
    let answer = send(inputs);
    // Back first: a desktop that a thread is on cannot be closed.
    let _ = unsafe { SetThreadDesktop(own) };
    Some((answer, prompt?))
}

fn visible_prompt(desktop: &InputDesktop) -> Option<u32> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let prompt = unsafe { IsWindowVisible(window) }.as_bool().then(|| prompt_process(window)).flatten();
        if prompt.is_some() {
            unsafe { *(found.0 as *mut Option<u32>) = prompt };
        }
        BOOL::from(prompt.is_none())
    }
    let mut found = None;
    let _ = unsafe { EnumDesktopWindows(Some(desktop.0), Some(look), LPARAM(&raw mut found as isize)) };
    found
}

fn is_prompt(window: HWND) -> bool {
    prompt_process(window).is_some()
}

/// The process of the User Account Control prompt that a window belongs to: each prompt has its own.
fn prompt_process(window: HWND) -> Option<u32> {
    if window.is_invalid() {
        return None;
    }
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process_id)) };
    let mut folder = [0u16; 260];
    let length = unsafe { GetSystemDirectoryW(Some(&mut folder)) } as usize;
    let prompt = Path::new(&String::from_utf16_lossy(&folder[..length.min(folder.len())])).join(PROMPT_EXE);
    process_exe(process_id)?.eq_ignore_ascii_case(&prompt.to_string_lossy()).then_some(process_id)
}

fn process_exe(process_id: u32) -> Option<String> {
    let process = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }.ok()?);
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// Where the buttons and the wheel of `inputs` act: where the pointer is or was moved to before.
fn pressed_points(inputs: &[INPUT], cursor: (i32, i32), to_pixels: impl Fn(i32, i32, bool) -> (i32, i32)) -> Vec<(i32, i32)> {
    let mut at = cursor;
    let mut points = Vec::new();
    for input in inputs.iter().filter(|input| input.r#type == INPUT_MOUSE) {
        let mouse = unsafe { input.Anonymous.mi };
        if mouse.dwFlags.contains(MOUSEEVENTF_MOVE) {
            at = if mouse.dwFlags.contains(MOUSEEVENTF_ABSOLUTE) {
                to_pixels(mouse.dx, mouse.dy, mouse.dwFlags.contains(MOUSEEVENTF_VIRTUALDESK))
            } else {
                (at.0 + mouse.dx, at.1 + mouse.dy)
            };
        }
        if mouse.dwFlags.0 & !(MOUSEEVENTF_MOVE.0 | MOUSEEVENTF_ABSOLUTE.0 | MOUSEEVENTF_VIRTUALDESK.0) != 0 {
            points.push(at);
        }
    }
    points
}

/// The pixel of a normalized position on all screens together (`input::move_to`), or on the main one.
fn to_pixels(x: i32, y: i32, is_on_virtual_desktop: bool) -> (i32, i32) {
    let metric = |index| i64::from(unsafe { GetSystemMetrics(index) });
    let pixel = |value: i32, origin: i64, size: i64| (origin + i64::from(value) * size / 65536) as i32;
    if !is_on_virtual_desktop {
        return (pixel(x, 0, metric(SM_CXSCREEN)), pixel(y, 0, metric(SM_CYSCREEN)));
    }
    (
        pixel(x, metric(SM_XVIRTUALSCREEN), metric(SM_CXVIRTUALSCREEN)),
        pixel(y, metric(SM_YVIRTUALSCREEN), metric(SM_CYVIRTUALSCREEN)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_acts_where_the_pointer_is_then() {
        let plain = |x, y, _| (x, y);
        let press = input::left_button(true);
        assert_eq!(pressed_points(&[press], (5, 6), plain), [(5, 6)]);
        assert_eq!(pressed_points(&[input::wheel(120, false)], (5, 6), plain), [(5, 6)]);
        let moved = input::move_to(10, 20);
        assert!(pressed_points(&[moved], (5, 6), plain).is_empty());
        let target = to_pixels(unsafe { moved.Anonymous.mi.dx }, unsafe { moved.Anonymous.mi.dy }, true);
        assert_eq!(pressed_points(&[moved, press], (5, 6), to_pixels), [target]);
        assert_eq!(target, (10, 20));
        // Without the flag for all screens, the position is one of the main screen.
        let mut on_main = moved;
        on_main.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE;
        let told = |x, y, is_on_virtual_desktop| if is_on_virtual_desktop { (x, y) } else { (-1, -1) };
        assert_eq!(pressed_points(&[on_main, press], (5, 6), told), [(-1, -1)]);
        let middle = to_pixels(32768, 32768, false);
        assert_eq!(middle, unsafe { (GetSystemMetrics(SM_CXSCREEN) / 2, GetSystemMetrics(SM_CYSCREEN) / 2) });
    }

    #[test]
    fn only_the_prompts_program_is_one() {
        assert!(!is_prompt(HWND::default()));
        assert!(process_exe(std::process::id()).is_some_and(|exe| exe.to_lowercase().ends_with(".exe")));
    }
}
