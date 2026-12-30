//! The settings window's switch for remote control of administrator windows and User Account Control prompts (W-136): offered
//! while the input service is installed. The permission is not the server's to change (`dm_win::elevated_permission`): turning
//! it on starts the service's exe with a prompt, which then checks who is at the PC; turning it off asks the helper.

use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use dm_win::pipe::Owned;
use dm_win::{elevated_input, elevated_permission};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

use crate::server::Server;

/// What the switch shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Control {
    pub is_on: bool,
    /// Turning it on waits until no device is connected; turning it off never does.
    pub has_clients: bool,
    /// The last change is not answered yet, whichever settings window it was made in.
    pub is_changing: bool,
}

impl Control {
    /// `None` without the service.
    pub fn read(server: &Server) -> Option<Self> {
        elevated_permission::is_installed()
            .then(|| Self {
                is_on: elevated_permission::is_allowed(),
                has_clients: server.has_authenticated_clients(),
                is_changing: IS_CHANGING.load(Ordering::Acquire),
            })
    }

    pub fn can_change(self) -> bool {
        !self.is_changing && self.is_possible()
    }

    fn is_possible(self) -> bool {
        self.is_on || !self.has_clients
    }

    pub fn note_key(self) -> &'static str {
        if self.is_possible() { "settings.elevated_control_note" } else { "settings.elevated_control_disconnect" }
    }
}

/// The text of a change that failed, for the window to show; the user's own "No" is none.
static FAILURE: Mutex<Option<&'static str>> = Mutex::new(None);

pub fn take_failure() -> Option<&'static str> {
    FAILURE.lock().unwrap().take()
}

/// For a new settings window: what failed while none was open is not its news.
pub fn forget_old_failure() {
    if !IS_CHANGING.load(Ordering::Acquire) {
        take_failure();
    }
}

/// While `change` runs. The window it was made in can be closed and opened again meanwhile.
static IS_CHANGING: AtomicBool = AtomicBool::new(false);

/// On a thread of its own: it takes as long as the person at the PC does. Posts `message` to `window` at the end; a window
/// opened since looks for itself (`Control::read`, `take_failure`). Nothing while another change runs.
pub fn change(window: HWND, message: u32, is_on: bool) -> io::Result<()> {
    if IS_CHANGING.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let window = window.0 as isize;
    let started = thread::Builder::new().name("elevated-control".into()).spawn(move || {
        let window = HWND(window as *mut _);
        let failure = if is_on { turn_on(window) } else { turn_off(window) };
        *FAILURE.lock().unwrap() = failure;
        IS_CHANGING.store(false, Ordering::Release);
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
    });
    if started.is_err() {
        IS_CHANGING.store(false, Ordering::Release);
    }
    started.map(drop)
}

fn turn_on(window: HWND) -> Option<&'static str> {
    match run_elevated(window, w!("--allow")) {
        Ok(0) | Ok(2) => None,
        Ok(3) => Some("settings.elevated_control_no_check"),
        Ok(_) => Some("settings.elevated_control_failed"),
        Err(error) => failure(&error),
    }
}

fn turn_off(window: HWND) -> Option<&'static str> {
    let Err(error) = elevated_input::disallow() else { return None };
    crate::log!("elevated: the helper did not turn it off ({error}); asking for administrator rights");
    match run_elevated(window, w!("--disallow")) {
        Ok(0) => None,
        Ok(_) => Some("settings.elevated_control_failed"),
        Err(error) => failure(&error),
    }
}

fn failure(error: &windows::core::Error) -> Option<&'static str> {
    if error.code() == ERROR_CANCELLED.to_hresult() {
        return None;
    }
    crate::log!("elevated: cannot start the input service's program: {error}");
    Some("settings.elevated_control_failed")
}

/// Runs the service's exe, in Program Files, as administrator; its exit code.
fn run_elevated(window: HWND, argument: PCWSTR) -> windows::core::Result<u32> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let result = (|| {
        let exe = HSTRING::from(elevated_permission::service_folder()?.join(elevated_permission::SERVICE_EXE).as_path());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            hwnd: window,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: argument,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }?;
        let process = Owned(info.hProcess);
        let mut code = 0;
        unsafe {
            WaitForSingleObject(process.0, INFINITE);
            GetExitCodeProcess(process.0, &mut code)?;
        }
        Ok(code)
    })();
    unsafe { CoUninitialize() };
    result
}

#[cfg(test)]
mod tests {
    use super::Control;

    #[test]
    fn it_can_always_be_turned_off_but_not_on_while_a_device_is_connected() {
        let control = |is_on, has_clients| Control { is_on, has_clients, is_changing: false };
        assert!(control(false, false).can_change());
        assert!(!control(false, true).can_change());
        assert!(control(true, true).can_change());
    }

    #[test]
    fn a_change_that_waits_for_its_answer_allows_no_other() {
        let control = Control { is_on: true, has_clients: false, is_changing: true };
        assert!(!control.can_change());
        assert_eq!(control.note_key(), Control { is_changing: false, ..control }.note_key());
    }
}
