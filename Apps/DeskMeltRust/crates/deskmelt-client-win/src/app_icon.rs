//! The application icon of the client's own windows (main, settings, add server, unlock) and of the About page: made
//! from the embedded icon file (`resources/deskmelt.ico`, the exe's icon on MinGW builds; MSVC builds have no resource
//! step), the frame that fits the size asked for. Without it a window's title bar and taskbar button show the system's
//! generic icon.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, HICON, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON,
};

const APP_ICON: &[u8] = include_bytes!("../resources/deskmelt.ico");

thread_local! {
    /// The icons made so far by their size in pixels: a window does not own the icon it shows, and a size is asked for
    /// again whenever a window opens, so each is made once and kept (a handful of sizes at most).
    static ICONS: RefCell<Vec<(i32, HICON)>> = const { RefCell::new(Vec::new()) };
}

/// The application icon at `pixels` square, `None` if the embedded file cannot give one.
pub fn icon_of_size(pixels: i32) -> Option<HICON> {
    ICONS.with(|icons| {
        let mut icons = icons.borrow_mut();
        if let Some((_, icon)) = icons.iter().find(|(size, _)| *size == pixels) {
            return Some(*icon);
        }
        let frame = dm_core::app_icon::frame_for(APP_ICON, u32::try_from(pixels).ok()?)?;
        // 0x00030000: the icon resource format version CreateIconFromResourceEx requires.
        let icon = unsafe { CreateIconFromResourceEx(frame, true, 0x0003_0000, pixels, pixels, LR_DEFAULTCOLOR) }.ok()?;
        icons.push((pixels, icon));
        Some(icon)
    })
}

/// Gives `window` the application icon for its title bar (small) and its taskbar button and Alt+Tab (big), at the size
/// its monitor's DPI asks for.
pub fn set_window_icons(window: HWND) {
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
        let pixels = unsafe { GetSystemMetricsForDpi(metric, dpi) };
        if let Some(icon) = icon_of_size(pixels) {
            unsafe { SendMessageW(window, WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(icon.0 as isize))) };
        }
    }
}
