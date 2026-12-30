//! The notification-area icon (the Mac server's menu bar item). Clicking it opens the panel (`tray_panel`). Runs the
//! message loop on the main thread.

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, CreateWindowExW, DefWindowProcW, DestroyIcon, DispatchMessageW, GetMessageW, HICON,
    ICON_BIG, ICON_SMALL, IDI_APPLICATION, KillTimer, LR_DEFAULTCOLOR, LoadIconW, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SM_CXICON, SM_CXSMICON, SendMessageW, SetTimer, TranslateMessage,
    WINDOW_EX_STYLE, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_DPICHANGED, WM_LBUTTONUP, WM_RBUTTONUP, WM_SETICON,
    WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{Result, w};

use super::{pairing_qr, pairing_short_code, settings_window, setup_window, tray_panel, update_approval};
use crate::app_icon;
use crate::log;
use crate::server::Server;

const CALLBACK: u32 = WM_APP + 1;
/// Posted to the tray window when an update's installer waits for the server to end (W-133).
const WM_QUIT_FOR_UPDATE: u32 = WM_APP + 2;
// Commands the panel posts to the tray window as `WM_COMMAND`.
pub(super) const QUIT: usize = 4;
pub(super) const SETTINGS: usize = 5;
pub(super) const SHOW_QR: usize = 6;
pub(super) const SETUP_GUIDE: usize = 7;
pub(super) const PAIR_WITH_CODE: usize = 8;
/// The timer that opens the first-run setup guide once after the notification-area icon is registered.
const FIRST_RUN_SETUP_TIMER: usize = 1;

static SERVER: OnceLock<Arc<Server>> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
/// The `HICON` shown in the notification area (an `isize`, since `HICON` is not `Sync`); owned here and replaced when
/// the monitor's DPI changes.
static ICON: AtomicIsize = AtomicIsize::new(0);
/// The tray window, for the updater's thread.
static TRAY_WINDOW: AtomicIsize = AtomicIsize::new(0);

const UPDATES: dm_win::updater::App = dm_win::updater::App {
    name: "DeskMelt Server",
    version: env!("CARGO_PKG_VERSION"),
    // Another feed only in a build made to test the updates.
    feed_url: match option_env!("DESKMELT_SERVER_FEED") {
        Some(url) => url,
        None => "https://products.desireforwealth.com/appcast/deskmelt-server-windows/appcast.xml",
    },
    registry_path: "Software\\DeskMelt\\Server\\Updates",
};

/// The DeskMelt icon at `size` pixels. The system's generic icon stands in if the embedded one cannot be made.
pub(super) fn icon_of_size(size: u32) -> HICON {
    let Some(frame) = app_icon::frame_for(app_icon::ICO, size) else {
        return unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
    };
    // 0x00030000: the icon resource format version CreateIconFromResourceEx requires.
    match unsafe { CreateIconFromResourceEx(frame, true, 0x0003_0000, size as i32, size as i32, LR_DEFAULTCOLOR) } {
        Ok(icon) => icon,
        Err(error) => {
            log!("cannot make the icon: {error}");
            unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default()
        }
    }
}

thread_local! {
    /// Cached window icons by pixel size (mirrors `deskmelt-client-win/src/app_icon.rs`).
    static WINDOW_ICONS: RefCell<Vec<(u32, HICON)>> = const { RefCell::new(Vec::new()) };
}

fn cached_window_icon(pixels: u32) -> HICON {
    WINDOW_ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        if let Some((_, icon)) = icons.iter().find(|(size, _)| *size == pixels) {
            return *icon;
        }
        let icon = icon_of_size(pixels);
        icons.push((pixels, icon));
        icon
    })
}

/// Gives `window` the DeskMelt application icon for its title bar (small) and taskbar / Alt+Tab (big) at the
/// window's current DPI, matching the Windows client (`deskmelt-client-win/src/app_icon.rs`).
pub(super) fn set_window_icons(window: HWND) {
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        let pixels = unsafe { GetSystemMetricsForDpi(metric, dpi) }.max(16) as u32;
        let icon = cached_window_icon(pixels);
        unsafe {
            SendMessageW(window, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize)));
        }
    }
}

/// The icon at the notification area's size on `window`'s monitor.
fn make_icon(window: HWND) -> HICON {
    icon_of_size(unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(window).max(96)) }.max(16) as u32)
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: CALLBACK,
        hIcon: HICON(ICON.load(Ordering::Relaxed) as *mut _),
        ..Default::default()
    };
    let tip: Vec<u16> = "DeskMelt Server".encode_utf16().collect();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    data
}

/// Makes the icon for the window's monitor and shows it (`NIM_ADD`) or swaps it in (`NIM_MODIFY`).
fn show_icon(window: HWND, action: NOTIFY_ICON_MESSAGE) {
    let old = ICON.swap(make_icon(window).0 as isize, Ordering::Relaxed);
    let _ = unsafe { Shell_NotifyIconW(action, &icon_data(window)) };
    if old != 0 {
        let _ = unsafe { DestroyIcon(HICON(old as *mut _)) };
    }
}

/// Shows the icon and runs the message loop until Quit. `opens_setup`: opens the first-run setup guide once at
/// launch until "Done" is clicked (matching Mac `ServerController.opensSetupAtLaunch`).
pub fn run(server: Arc<Server>, opens_setup: bool) -> Result<()> {
    struct Apartment(bool);
    impl Drop for Apartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    RoUninitialize();
                }
            }
        }
    }
    let _apartment = Apartment(unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.is_ok());
    let _ = SERVER.set(server);
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        lpszClassName: w!("DeskMeltServerTray"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("DeskMeltServerTray"),
            w!("DeskMelt Server"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    let _ = TASKBAR_CREATED.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    TRAY_WINDOW.store(window.0 as isize, Ordering::Relaxed);
    show_icon(window, NIM_ADD);
    // A named instance runs beside the installed server for tests: it is not the one to replace.
    if SERVER.get().is_some_and(|server| server.arguments.instance.is_none()) {
        if update_approval::is_needed() {
            update_approval::watch(quit_for_update);
            dm_win::updater::start(&UPDATES, || log!("the server stays until an administrator approves the update"));
        } else {
            dm_win::updater::start(&UPDATES, quit_for_update);
        }
    }
    if opens_setup {
        unsafe { SetTimer(Some(window), FIRST_RUN_SETUP_TIMER, 600, None) };
    }
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        if settings_window::translate_message(&message)
            || setup_window::translate_message(&message)
            || tray_panel::translate_message(&message)
            || pairing_short_code::translate_message(&message)
        {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    dm_win::updater::stop();
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(window)) };
    let _ = unsafe { DestroyIcon(HICON(ICON.swap(0, Ordering::Relaxed) as *mut _)) };
    Ok(())
}

fn quit_for_update() {
    let window = HWND(TRAY_WINDOW.load(Ordering::Relaxed) as *mut _);
    let _ = unsafe { PostMessageW(Some(window), WM_QUIT_FOR_UPDATE, WPARAM(0), LPARAM(0)) };
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == CALLBACK {
        let event = (lparam.0 & 0xFFFF) as u32;
        if event == WM_RBUTTONUP || event == WM_LBUTTONUP || event == WM_CONTEXTMENU {
            tray_panel::toggle(SERVER.get().cloned(), window);
        }
        return LRESULT(0);
    }
    if message == WM_QUIT_FOR_UPDATE {
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    if message == WM_COMMAND {
        perform_command(window, wparam.0 & 0xffff);
        return LRESULT(0);
    }
    if message == WM_TIMER && wparam.0 == FIRST_RUN_SETUP_TIMER {
        let _ = unsafe { KillTimer(Some(window), FIRST_RUN_SETUP_TIMER) };
        log!("first start: opening the setup guide");
        if let Some(server) = SERVER.get()
            && let Err(error) = setup_window::open(server.clone())
        {
            settings_window::show_error(window, "setup.window_failed", &error.to_string());
        }
        return LRESULT(0);
    }
    if Some(&message) == TASKBAR_CREATED.get() {
        // Explorer restarted: the icon is gone.
        show_icon(window, NIM_ADD);
        return LRESULT(0);
    }
    if message == WM_DPICHANGED {
        show_icon(window, NIM_MODIFY);
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn perform_command(window: HWND, command: usize) {
    let Some(server) = SERVER.get() else { return };
    match command {
        SHOW_QR => {
            if let Err(error) = pairing_qr::open(server.clone()) {
                settings_window::show_error(window, "pairing_qr.window_failed", &error.to_string());
            }
        }
        PAIR_WITH_CODE => {
            if let Err(error) = pairing_short_code::open(server.clone()) {
                settings_window::show_error(window, "pair_code.window_failed", &error.to_string());
            }
        }
        SETTINGS => {
            if let Err(error) = settings_window::open(server.clone()) {
                settings_window::show_error(window, "settings.window_failed", &error.to_string());
            }
        }
        SETUP_GUIDE => {
            if let Err(error) = setup_window::open(server.clone()) {
                settings_window::show_error(window, "setup.window_failed", &error.to_string());
            }
        }
        QUIT => {
            log!("quit from the panel");
            unsafe {
                PostQuitMessage(0);
            }
        }
        _ => {}
    }
}

/// Puts `text` on the clipboard (the pairing code's copy buttons), through `dm_win::clipboard` shared with the client.
pub(super) fn copy_text(window: HWND, text: &str) -> Result<()> {
    if dm_win::clipboard::set_text(window, text) {
        Ok(())
    } else {
        Err(windows::core::Error::from(windows::Win32::Foundation::CLIPBRD_E_CANT_OPEN))
    }
}
