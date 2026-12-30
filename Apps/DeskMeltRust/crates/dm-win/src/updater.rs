//! Updates of the installed Windows apps with WinSparkle, Sparkle for Windows (W-133). The installers put
//! `WinSparkle.dll` beside the app; a copy without it (one exe of `deploy-all`, a development build) has no updates.
//!
//! The rules are those of the Mac apps (`AppUpdateController`): one feed per app, one EdDSA key for all, a check once a
//! day, and never an install without asking, since an updated server may refuse clients that are not updated yet.

use std::ffi::{CString, c_char, c_int};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{ERROR_SUCCESS, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_ANY, RegGetValueW};
use windows::core::{HSTRING, PCSTR, PCWSTR, w};

const LIBRARY: &str = "WinSparkle.dll";
/// `SUPublicEDKey` of the Mac apps (`project.yml`). The private key is only in the release Mac's login keychain.
const PUBLIC_KEY: &str = "z37LGob8ms9mueTaUwYxhvxvBfMNs52QBtHeZJBf7eA=";

/// What tells one app's updates from another's.
pub struct App {
    pub name: &'static str,
    pub version: &'static str,
    pub feed_url: &'static str,
    /// Below `HKEY_CURRENT_USER`: whether to check, the last check, a skipped version.
    pub registry_path: &'static str,
}

macro_rules! winsparkle {
    ($($name:ident($($argument:ty),*) $(-> $result:ty)?;)*) => {
        struct Api { $($name: unsafe extern "C" fn($($argument),*) $(-> $result)?,)* }

        impl Api {
            /// `None` when the library lacks one of the functions.
            unsafe fn of(library: HMODULE) -> Option<Self> {
                Some(Self { $($name: {
                    let name = concat!("win_sparkle_", stringify!($name), "\0");
                    let function = unsafe { GetProcAddress(library, PCSTR(name.as_ptr())) }?;
                    unsafe {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn($($argument),*) $(-> $result)?>(function)
                    }
                },)* })
            }
        }
    };
}

winsparkle! {
    set_lang(*const c_char);
    set_appcast_url(*const c_char);
    set_eddsa_public_key(*const c_char) -> c_int;
    set_app_details(PCWSTR, PCWSTR, PCWSTR);
    set_registry_path(*const c_char);
    set_shutdown_request_callback(extern "C" fn());
    init();
    cleanup();
    set_automatic_check_for_updates(c_int);
    get_automatic_check_for_updates() -> c_int;
    get_last_check_time() -> i64;
    check_update_with_ui();
}

struct Updater {
    api: Api,
    quit: fn(),
    /// The daily check runs. WinSparkle starts it only in `init`, and only when the checks are on by then.
    checks_daily: AtomicBool,
}

static UPDATER: OnceLock<Updater> = OnceLock::new();

/// Sets the updates up when WinSparkle is beside the app. `quit` is called on another thread once the installer has been
/// started: it asks the app's own thread to quit, and the installer waits for that. (The server on a PC with the input service
/// quits later: `deskmelt-server-win`, `win::update_approval`.)
pub fn start(app: &App, quit: fn()) {
    let Some(api) = load() else { return };
    let text = |value: &str| CString::new(value).expect("no NUL in the update settings");
    let is_first_start = !has_choice(app.registry_path);
    unsafe {
        if let Some(language) = crate::locale::preferred_ui_languages().first() {
            (api.set_lang)(text(language).as_ptr());
        }
        (api.set_appcast_url)(text(app.feed_url).as_ptr());
        if (api.set_eddsa_public_key)(text(PUBLIC_KEY).as_ptr()) != 1 {
            crate::log!("updates are off: WinSparkle did not take the public key");
            return;
        }
        let details = [HSTRING::from("DeskMelt"), HSTRING::from(app.name), HSTRING::from(app.version)];
        (api.set_app_details)(PCWSTR(details[0].as_ptr()), PCWSTR(details[1].as_ptr()), PCWSTR(details[2].as_ptr()));
        (api.set_registry_path)(text(app.registry_path).as_ptr());
        (api.set_shutdown_request_callback)(shutdown_requested);
        if is_first_start {
            // `SUEnableAutomaticChecks` of the Mac apps; without a choice WinSparkle asks for one with a dialog.
            (api.set_automatic_check_for_updates)(1);
        }
    }
    // Also with the checks off: only `init` deletes the installer of the last update from the temporary folder. A choice
    // is stored by now, so it asks nothing, and with the checks off it starts none.
    let updater = UPDATER.get_or_init(|| Updater { checks_daily: AtomicBool::new(checks_are_on(&api)), api, quit });
    unsafe { (updater.api.init)() };
    crate::log!("updates: {} (automatic: {})", app.feed_url, checks_automatically());
}

/// Whether this copy of the app updates itself.
pub fn is_available() -> bool {
    UPDATER.get().is_some()
}

pub fn checks_automatically() -> bool {
    UPDATER.get().is_some_and(|updater| checks_are_on(&updater.api))
}

pub fn set_checks_automatically(is_on: bool) {
    let Some(updater) = UPDATER.get() else { return };
    unsafe { (updater.api.set_automatic_check_for_updates)(c_int::from(is_on)) };
    updater.start_daily_check();
}

/// Unix seconds; `None` before the first check.
pub fn last_check() -> Option<u64> {
    let time = unsafe { (UPDATER.get()?.api.get_last_check_time)() };
    u64::try_from(time).ok().filter(|seconds| *seconds > 0)
}

/// Checks now, in WinSparkle's own window, which also says when there is nothing new.
pub fn check_now() {
    if let Some(updater) = UPDATER.get() {
        unsafe { (updater.api.check_update_with_ui)() };
    }
}

/// Closes WinSparkle's window and thread. For the end of the app, after its message loop.
pub fn stop() {
    if let Some(updater) = UPDATER.get() {
        unsafe { (updater.api.cleanup)() };
    }
}

impl Updater {
    /// Runs WinSparkle's daily check once the checks are turned on after a start with them off; it stops looking by itself
    /// when they are turned off again. Never a second time: every `init` with the checks on starts another thread.
    fn start_daily_check(&self) {
        if checks_are_on(&self.api) && !self.checks_daily.swap(true, Ordering::Relaxed) {
            unsafe { (self.api.init)() };
        }
    }
}

fn checks_are_on(api: &Api) -> bool {
    unsafe { (api.get_automatic_check_for_updates)() == 1 }
}

extern "C" fn shutdown_requested() {
    crate::log!("the installer of an update was started");
    if let Some(updater) = UPDATER.get() {
        (updater.quit)();
    }
}

fn load() -> Option<Api> {
    let path = std::env::current_exe().ok()?.with_file_name(LIBRARY);
    if !path.is_file() {
        return None;
    }
    // By its full path, and what it needs only from its own folder and System32.
    let library = unsafe { LoadLibraryExW(&HSTRING::from(path.as_path()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    match library {
        Ok(library) => {
            let api = unsafe { Api::of(library) };
            if api.is_none() {
                crate::log!("updates are off: {LIBRARY} lacks a function");
            }
            api
        }
        Err(error) => {
            crate::log!("updates are off: cannot load {LIBRARY}: {error}");
            None
        }
    }
}

/// Whether "Check for Updates Automatically" was ever set.
fn has_choice(registry_path: &str) -> bool {
    let path = HSTRING::from(registry_path);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &path, w!("CheckForUpdates"), RRF_RT_ANY, None, None, None) == ERROR_SUCCESS }
}
