//! `--allow`: an administrator at the PC allows remote control of administrator windows and User Account Control prompts
//! (`dm_win::elevated_permission`). Started by the server's settings window with a prompt of its own, from Program Files, so
//! that what asks for the PIN or the password is not a program the user's others can change.
//!
//! Who is at the PC is checked with Windows Hello (face, fingerprint, PIN), or with the password on a PC without it.

use std::io;
use std::thread;
use std::time::Duration;

use dm_core::elevated_ipc::SYSTEM_SID;
use dm_win::elevated_input::current_session;
use dm_win::pipe::Owned;
use dm_win::{elevated_permission, log};
use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE, HWND, LPARAM, LRESULT, NO_ERROR, WPARAM};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::Security::Credentials::{
    CRED_PACK_PROTECTED_CREDENTIALS, CREDUI_INFOW, CREDUIWIN_ENUMERATE_CURRENT_USER, CredUIPromptForWindowsCredentialsW,
    CredUnPackAuthenticationBufferW,
};
use windows::Win32::Security::{LOGON32_LOGON_NETWORK, LOGON32_PROVIDER_DEFAULT, LogonUserW};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
use windows::Win32::System::WinRT::{IUserConsentVerifierInterop, RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics, HWND_TOPMOST, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindow, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, factory, w};
use windows_future::IAsyncOperation;

use crate::install::require_elevation;
use crate::service::{current_token, user_sid};

#[derive(Debug, PartialEq, Eq)]
enum Check {
    Passed,
    Cancelled,
    /// No Windows Hello, and no password that could be checked.
    Impossible(String),
}

/// The exit code (`main`).
pub fn allow() -> i32 {
    match try_allow() {
        Ok(Check::Passed) => {
            log!("permit: remote control of administrator windows and prompts allowed at the PC");
            0
        }
        Ok(Check::Cancelled) => {
            log!("permit: not allowed: the check of the person was cancelled or failed");
            2
        }
        Ok(Check::Impossible(reason)) => {
            log!("permit: not allowed: cannot check the person: {reason}");
            3
        }
        Err(error) => {
            log!("permit: not allowed: {error}");
            1
        }
    }
}

fn try_allow() -> io::Result<Check> {
    require_elevation()?;
    if !elevated_permission::is_installed() {
        return Err(io::Error::other("the service is not installed"));
    }
    // Not over Remote Desktop, and not from a service or SSH.
    if current_session() != Some(unsafe { WTSGetActiveConsoleSessionId() }) {
        return Err(io::Error::other("not at the PC's screen"));
    }
    let check = check_person()?;
    if check == Check::Passed {
        elevated_permission::set_allowed(true)?;
    }
    Ok(check)
}

pub fn disallow() -> io::Result<()> {
    require_elevation()?;
    elevated_permission::set_allowed(false)?;
    log!("permit: remote control of administrator windows and prompts turned off");
    Ok(())
}

fn check_person() -> io::Result<Check> {
    let owner = Owner::new()?;
    // On a thread of its own: Windows sends messages to the owner of its dialogs, which this thread has to answer meanwhile.
    let window = owner.0.0 as usize;
    let check = thread::spawn(move || ask(HWND(window as *mut _)));
    while !check.is_finished() {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        thread::sleep(Duration::from_millis(10));
    }
    check.join().unwrap_or_else(|_| Err(io::Error::other("the check failed")))
}

fn ask(owner: HWND) -> io::Result<Check> {
    match windows_hello(owner) {
        Ok(UserConsentVerificationResult::Verified) => Ok(Check::Passed),
        Ok(
            result @ (UserConsentVerificationResult::DeviceNotPresent
            | UserConsentVerificationResult::NotConfiguredForUser
            | UserConsentVerificationResult::DisabledByPolicy),
        ) => {
            log!("permit: no Windows Hello ({}); asking for the password", result.0);
            password(owner)
        }
        Ok(_) => Ok(Check::Cancelled),
        Err(error) => {
            log!("permit: Windows Hello failed ({error}); asking for the password");
            password(owner)
        }
    }
}

fn message() -> HSTRING {
    // The primary language of the identifier; 0x11 is Japanese.
    let is_japanese = unsafe { GetUserDefaultUILanguage() } & 0x3FF == 0x11;
    HSTRING::from(if is_japanese {
        "管理者のウィンドウとユーザー アカウント制御を、接続した端末から操作できるようにします。"
    } else {
        "Connected devices will be able to control administrator windows and User Account Control prompts."
    })
}

fn windows_hello(owner: HWND) -> windows::core::Result<UserConsentVerificationResult> {
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
    let operation: IAsyncOperation<UserConsentVerificationResult> =
        unsafe { interop.RequestVerificationForWindowAsync(owner, &message()) }?;
    operation.join()
}

/// The password of the user this runs as, checked by signing in with it (a network sign-in, which shows and starts nothing).
fn password(owner: HWND) -> io::Result<Check> {
    let (caption, text) = (HSTRING::from("DeskMelt"), message());
    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: owner,
        pszMessageText: PCWSTR(text.as_ptr()),
        pszCaptionText: PCWSTR(caption.as_ptr()),
        ..Default::default()
    };
    let (mut package, mut packed, mut size) = (0, std::ptr::null_mut(), 0);
    let status = unsafe {
        CredUIPromptForWindowsCredentialsW(
            Some(&info),
            0,
            &mut package,
            None,
            0,
            &mut packed,
            &mut size,
            None,
            CREDUIWIN_ENUMERATE_CURRENT_USER,
        )
    };
    if status == ERROR_CANCELLED.0 {
        return Ok(Check::Cancelled);
    }
    if status != NO_ERROR.0 {
        return Ok(Check::Impossible(format!("no password prompt (error {status})")));
    }
    let (mut user, mut domain, mut secret) = ([0u16; 512], [0u16; 512], [0u16; 512]);
    let (mut user_length, mut domain_length, mut secret_length) = (512, 512, 512);
    let unpacked = unsafe {
        CredUnPackAuthenticationBufferW(
            CRED_PACK_PROTECTED_CREDENTIALS,
            packed,
            size,
            Some(PWSTR(user.as_mut_ptr())),
            &mut user_length,
            Some(PWSTR(domain.as_mut_ptr())),
            Some(&mut domain_length),
            Some(PWSTR(secret.as_mut_ptr())),
            &mut secret_length,
        )
    };
    unsafe {
        wipe(packed.cast(), size as usize);
        CoTaskMemFree(Some(packed));
    }
    let mut token = HANDLE::default();
    let signed_in = unpacked.and_then(|()| unsafe {
        LogonUserW(
            PCWSTR(user.as_ptr()),
            PCWSTR(domain.as_ptr()),
            PCWSTR(secret.as_ptr()),
            LOGON32_LOGON_NETWORK,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        )
    });
    unsafe { wipe(secret.as_mut_ptr().cast(), size_of_val(&secret)) };
    if let Err(error) = signed_in {
        // A wrong password, or an account that has none.
        return Ok(Check::Impossible(error.message()));
    }
    let person = user_sid(&Owned(token))?;
    let is_the_user = person == user_sid(&current_token()?)? && person != SYSTEM_SID;
    Ok(if is_the_user { Check::Passed } else { Check::Impossible("another user signed in".into()) })
}

/// Overwrites a secret, in a way the compiler does not leave out.
unsafe fn wipe(start: *mut u8, length: usize) {
    for offset in 0..length {
        unsafe { start.add(offset).write_volatile(0) };
    }
}

/// An invisible window in the middle of the screen, in front: Windows shows its dialogs over it.
struct Owner(HWND);

impl Owner {
    fn new() -> io::Result<Self> {
        unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(window, message, w, l) }
        }
        let class = w!("DeskMeltInputServicePermit");
        let instance = unsafe { GetModuleHandleW(None) }?.into();
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class,
                hbrBackground: HBRUSH::default(),
                ..Default::default()
            });
            let (x, y) = (GetSystemMetrics(SM_CXSCREEN) / 2, GetSystemMetrics(SM_CYSCREEN) / 2);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                w!("DeskMelt"),
                WS_POPUP,
                x,
                y,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?;
            let _ = ShowWindow(window, SW_SHOW);
            let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(window);
            Ok(Self(window))
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
