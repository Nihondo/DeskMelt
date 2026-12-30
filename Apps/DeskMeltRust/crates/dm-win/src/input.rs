//! Injected input: key strokes from `dm_core::keymap`, Unicode text, the pointer in physical pixels, and bringing a
//! window to the front first (`docs/windows-wise-token.md` §5.4, S14). Shared by the server and its elevated input helper
//! (`deskmelt-input-service`, W-136), which does the same from a process that UIPI does not hold back.

use std::thread::sleep;
use std::time::{Duration, Instant};

use dm_core::keymap::{KeyStroke, MODIFIER_KEYS, VK_LWIN, VK_RWIN, WinKey};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    GetAsyncKeyState, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_DIVIDE, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GW_OWNER, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindow, GetWindowThreadProcessId, IsIconic,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE, SetForegroundWindow,
    ShowWindow,
};

/// What puts input into Windows for the server's input thread: this process (`Local`), or the elevated helper for windows of
/// apps that run as administrator (`crate::elevated_input::ElevatedInput`, W-136).
pub trait InputSink {
    /// `send`.
    fn send(&self, inputs: &[INPUT]) -> u32;
    /// `bring_to_front`.
    fn bring_to_front(&self, window: HWND, method: FocusMethod, timeout: Duration) -> Option<Duration>;
    /// `input_method_open`.
    fn input_method_open(&self, window: HWND) -> Option<bool>;
    /// `set_input_method_open`.
    fn set_input_method_open(&self, window: HWND, is_open: bool);
}

/// This process itself.
pub struct Local;

impl InputSink for Local {
    fn send(&self, inputs: &[INPUT]) -> u32 {
        send(inputs)
    }

    fn bring_to_front(&self, window: HWND, method: FocusMethod, timeout: Duration) -> Option<Duration> {
        bring_to_front(window, method, timeout)
    }

    fn input_method_open(&self, window: HWND) -> Option<bool> {
        input_method_open(window)
    }

    fn set_input_method_open(&self, window: HWND, is_open: bool) {
        set_input_method_open(window, is_open);
    }
}

fn keyboard(virtual_key: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(virtual_key), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

/// One key going down or up.
pub fn key(stroke: KeyStroke) -> INPUT {
    let up = if stroke.is_down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    match stroke.key {
        WinKey::Scan { code, extended } => {
            let extended = if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
            keyboard(0, u16::from(code), KEYEVENTF_SCANCODE | extended | up)
        }
        WinKey::Virtual(code) => {
            let scan = unsafe { MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_VSC) } as u16;
            // Keypad / and the Windows keys are the only virtual keys here with the E0 prefix.
            let is_extended = code == VK_DIVIDE.0 || code == VK_LWIN || code == VK_RWIN;
            let extended = if is_extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
            keyboard(code, scan, extended | up)
        }
    }
}

/// The modifier keys Windows has down right now (`GetAsyncKeyState`, which also counts the keys `SendInput` pressed), for
/// `KeyTranslator::stray_releases`.
pub fn modifier_keys_down() -> Vec<WinKey> {
    MODIFIER_KEYS.iter().filter(|&&(vk, _)| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0).map(|&(_, key)| key).collect()
}

/// The mouse buttons Windows has down right now (`GetAsyncKeyState`, which also counts what `SendInput` pressed), as
/// `MouseButton as u8`, for `dm_core::buttons::stray_buttons`. Empty when the buttons are swapped: the physical state that
/// `GetAsyncKeyState` reports then is not the logical button `SendInput` presses.
pub fn mouse_buttons_down() -> Vec<u8> {
    if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        return Vec::new();
    }
    [(0x01, 0u8), (0x02, 1), (0x04, 2)]
        .into_iter()
        .filter(|&(vk, _)| unsafe { GetAsyncKeyState(vk) } < 0)
        .map(|(_, button)| button)
        .collect()
}

pub fn keys(strokes: &[KeyStroke]) -> Vec<INPUT> {
    strokes.iter().copied().map(key).collect()
}

/// Text typed one UTF-16 unit per event (surrogate pairs as two), independent of the keyboard layout and the IME.
pub fn text(text: &str) -> Vec<INPUT> {
    text.encode_utf16()
        .flat_map(|unit| [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|flags| keyboard(0, unit, flags)))
        .collect()
}

/// Types `value` as `text` does, but in the pieces `dm_core::typing::pieces` gives, `PACE` apart (W-72: Notepad mangled
/// text with spaces or punctuation sent in one go). False if Windows did not take every event.
pub fn type_paced(value: &str) -> bool {
    type_paced_with(&Local, value)
}

/// `type_paced` through `sink`.
pub fn type_paced_with(sink: &dyn InputSink, value: &str) -> bool {
    let mut all_taken = true;
    for (index, piece) in dm_core::typing::pieces(value).into_iter().enumerate() {
        if index > 0 {
            sleep(dm_core::typing::PACE);
        }
        let events = text(piece);
        all_taken &= sink.send(&events) as usize == events.len();
    }
    all_taken
}

fn mouse(dx: i32, dy: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

/// The pointer to a point in physical pixels of the virtual desktop (all monitors, which can lie at negative
/// coordinates).
/// Whether a point (physical pixels) is on a monitor.
pub fn is_on_screen(x: i32, y: i32) -> bool {
    !unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_invalid()
}

pub fn move_to(x: i32, y: i32) -> INPUT {
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
        )
    };
    // Well inside the pixel, whether Windows rounds `normalized * size / 65536` or drops the fraction: aiming at its
    // edge landed on the next one now and then (a window's bottom row on the taskbar below it).
    let normalize = |value: i32, origin: i32, size: i32| {
        ((f64::from(value - origin) + 0.375) * 65536.0 / f64::from(size)).floor().clamp(0.0, 65535.0) as i32
    };
    mouse(
        normalize(x, left, width),
        normalize(y, top, height),
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    )
}

/// Ends caption-button hover when the client stops owning this window's pointer (or starts a new view).
/// Moving the real cursor to dismiss a highlight could disturb another window or desktop user.
pub fn clear_nonclient_hover(window: HWND) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_NCMOUSELEAVE};
    unsafe {
        let _ = PostMessageW(Some(window), WM_NCMOUSELEAVE, WPARAM(0), LPARAM(0));
    }
}

pub fn left_button(is_down: bool) -> INPUT {
    mouse(0, 0, if is_down { MOUSEEVENTF_LEFTDOWN } else { MOUSEEVENTF_LEFTUP })
}

/// A mouse button at the pointer's position.
pub fn button(button: dm_protocol::MouseButton, is_down: bool) -> INPUT {
    use dm_protocol::MouseButton::{Left, Other, Right};
    let flags = match (button, is_down) {
        (Left, true) => MOUSEEVENTF_LEFTDOWN,
        (Left, false) => MOUSEEVENTF_LEFTUP,
        (Right, true) => MOUSEEVENTF_RIGHTDOWN,
        (Right, false) => MOUSEEVENTF_RIGHTUP,
        (Other, true) => MOUSEEVENTF_MIDDLEDOWN,
        (Other, false) => MOUSEEVENTF_MIDDLEUP,
    };
    mouse(0, 0, flags)
}

/// Wheel movement in Windows units (120 is one notch; smaller amounts scroll smoothly where apps support it).
/// Positive scrolls up, or right for `horizontal`.
pub fn wheel(amount: i32, horizontal: bool) -> INPUT {
    let mut input = mouse(0, 0, if horizontal { MOUSEEVENTF_HWHEEL } else { MOUSEEVENTF_WHEEL });
    input.Anonymous.mi.mouseData = amount as u32;
    input
}

/// Moves the pointer and waits until Windows reports it there (S14: the first absolute move of a process was not in
/// place 50 ms later), so that a button press lands where it is meant to. Gives up after `timeout`.
pub fn move_and_wait(x: i32, y: i32, timeout: Duration) -> bool {
    move_and_wait_with(&Local, x, y, timeout)
}

/// `move_and_wait` through `sink`.
pub fn move_and_wait_with(sink: &dyn InputSink, x: i32, y: i32, timeout: Duration) -> bool {
    let start = Instant::now();
    sink.send(&[move_to(x, y)]);
    loop {
        let (actual_x, actual_y) = cursor();
        if (actual_x - x).abs() <= 1 && (actual_y - y).abs() <= 1 {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        sleep(Duration::from_millis(2));
        if start.elapsed() >= timeout / 2 {
            sink.send(&[move_to(x, y)]);
        }
    }
}

/// Number of events Windows took. UIPI blocking (input to an elevated window) is not reported here.
pub fn send(inputs: &[INPUT]) -> u32 {
    if inputs.is_empty() {
        return 0;
    }
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) }
}

pub fn cursor() -> (i32, i32) {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    (point.x, point.y)
}

/// How to bring a window to the front despite Windows' foreground lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusMethod {
    /// `SetForegroundWindow` only.
    Plain,
    /// An Alt press and release first: the process then counts as having received the last input.
    AltTap,
    /// `SetForegroundWindow` with this thread's input attached to the foreground window's thread.
    AttachThread,
}

/// Whether `window`, or a window it owns (a dialog), is in front.
pub fn is_in_front(window: HWND) -> bool {
    let mut current = unsafe { GetForegroundWindow() };
    for _ in 0..16 {
        if current == window {
            return true;
        }
        match unsafe { GetWindow(current, GW_OWNER) } {
            Ok(owner) if !owner.is_invalid() => current = owner,
            _ => return false,
        }
    }
    false
}

/// Brings `window` to the front and waits up to `timeout` until Windows reports it there.
/// Returns how long that took, or None if it did not get there.
pub fn bring_to_front(window: HWND, method: FocusMethod, timeout: Duration) -> Option<Duration> {
    let start = Instant::now();
    if is_in_front(window) {
        return Some(Duration::ZERO);
    }
    if unsafe { IsIconic(window) }.as_bool() {
        let _ = unsafe { ShowWindow(window, SW_RESTORE) };
    }
    match method {
        FocusMethod::Plain => {
            let _ = unsafe { SetForegroundWindow(window) };
        }
        FocusMethod::AltTap => {
            let alt = |up| keyboard(VK_MENU.0, 0, if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) });
            send(&[alt(false), alt(true)]);
            let _ = unsafe { SetForegroundWindow(window) };
        }
        FocusMethod::AttachThread => {
            let this = unsafe { GetCurrentThreadId() };
            let front = unsafe { GetWindowThreadProcessId(GetForegroundWindow(), None) };
            let attached = front != 0 && front != this && unsafe { AttachThreadInput(this, front, true) }.as_bool();
            let _ = unsafe { SetForegroundWindow(window) };
            if attached {
                let _ = unsafe { AttachThreadInput(this, front, false) };
            }
        }
    }
    while start.elapsed() < timeout {
        if is_in_front(window) {
            return Some(start.elapsed());
        }
        sleep(Duration::from_millis(5));
    }
    None
}

/// The input method of the control that has the keyboard focus in `window`'s thread: open (on) or not, asked through
/// its IME window. None when it does not answer.
pub fn input_method_open(window: HWND) -> Option<bool> {
    const IMC_GETOPENSTATUS: usize = 5;
    ime_control(window, IMC_GETOPENSTATUS, 0).map(|open| open != 0)
}

pub fn set_input_method_open(window: HWND, is_open: bool) {
    const IMC_SETOPENSTATUS: usize = 6;
    let _ = ime_control(window, IMC_SETOPENSTATUS, isize::from(is_open));
}

fn ime_control(window: HWND, command: usize, value: isize) -> Option<usize> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Input::Ime::ImmGetDefaultIMEWnd;
    use windows::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetGUIThreadInfo, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_IME_CONTROL,
    };
    let thread = unsafe { GetWindowThreadProcessId(window, None) };
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let focus = if unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok() && !info.hwndFocus.is_invalid() {
        info.hwndFocus
    } else {
        window
    };
    let ime_window = unsafe { ImmGetDefaultIMEWnd(focus) };
    if ime_window.is_invalid() {
        return None;
    }
    let mut result = 0usize;
    let answered = unsafe {
        SendMessageTimeoutW(
            ime_window,
            WM_IME_CONTROL,
            WPARAM(command),
            LPARAM(value),
            SMTO_ABORTIFHUNG,
            200,
            Some(&mut result),
        )
    };
    (answered.0 != 0).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    thread_local! {
        static EVENTS: RefCell<Vec<(isize, u32, usize, isize)>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "system" fn procedure(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if matches!(message, WM_NCMOUSELEAVE | WM_NCMOUSEMOVE | WM_MOUSEMOVE
            | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP) {
            EVENTS.with(|events| events.borrow_mut().push((window.0 as isize, message, wp.0, lp.0)));
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(window, message, wp, lp) }
    }

    #[test]
    fn clearing_caption_hover_notifies_only_the_target_without_mouse_input() {
        let instance = unsafe { GetModuleHandleW(None).unwrap() };
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure), hInstance: instance.into(),
            lpszClassName: w!("DeskMeltCaptionHoverTest"), ..Default::default()
        };
        unsafe { RegisterClassW(&class); }
        let create = || unsafe { CreateWindowExW(Default::default(), class.lpszClassName,
            w!("Caption hover test"), WS_OVERLAPPEDWINDOW, 0, 0, 200, 100,
            None, None, Some(instance.into()), None).unwrap() };
        let first = create();
        let second = create();
        EVENTS.with(|events| events.borrow_mut().clear());
        clear_nonclient_hover(first);
        EVENTS.with(|events| assert!(events.borrow().is_empty(), "leave must not call into another window synchronously"));
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, Some(first), WM_NCMOUSELEAVE, WM_NCMOUSELEAVE, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message); }
        }
        EVENTS.with(|events| assert_eq!(*events.borrow(), [(first.0 as isize, WM_NCMOUSELEAVE, 0, 0)]));
        unsafe {
            let _ = DestroyWindow(first);
            let _ = DestroyWindow(second);
        }
    }
}
