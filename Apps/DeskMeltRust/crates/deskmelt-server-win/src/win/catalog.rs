//! The windows the server offers (`WindowCatalog` on the Mac) and their IDs.
//!
//! Window IDs are the server's own, counting up from 1 and never reused while the server runs: each one remembers the
//! HWND, its process and when that process started, and is checked again on every use, so an HWND reused by another
//! window never reaches the wrong one. Clients do not reopen IDs from another run (`HelloAck.server_instance_id`).
//!
//! The displays come first, as windows for the entire screen with IDs counting down from `u32::MAX` (as on the Mac).

use std::collections::HashMap;

use dm_core::window::to_points;
use dm_protocol::{Rect, WindowInfo};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

use super::display::{self, Display};
use super::{app, window};

/// What a stream shows: a window, or a whole display offered as a window. Handles as numbers, so that streams can
/// move between threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Window(usize),
    Display(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    hwnd: usize,
    process_id: u32,
    process_started: u64,
}

#[derive(Default)]
pub struct Registry {
    /// Native codec acceptance exposes only its own synthetic windows, including for automatic thumbnails.
    #[cfg(test)]
    pub(crate) test_process_id: Option<u32>,
    #[cfg(test)]
    pub(crate) test_display_monitor: Option<usize>,
    next: u32,
    entries: HashMap<u32, Entry>,
    ids: HashMap<usize, u32>,
}

/// Desktop and shell windows that pass the Alt+Tab rule but are not apps.
const SHELL_CLASSES: [&str; 4] = ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"];

impl Registry {
    fn id(&mut self, hwnd: usize, process_id: u32, process_started: u64) -> u32 {
        let entry = Entry { hwnd, process_id, process_started };
        if let Some(&id) = self.ids.get(&hwnd)
            && self.entries.get(&id) == Some(&entry)
        {
            return id;
        }
        self.next += 1;
        self.entries.insert(self.next, entry);
        self.ids.insert(hwnd, self.next);
        self.next
    }

    /// The window an ID names, if it is still that window and the server still offers it.
    pub fn window(&self, id: u32) -> Option<HWND> {
        let hwnd = self.same_window(id)?;
        let summary = window::WindowSummary::of(hwnd);
        #[cfg(test)]
        if let Some(pid) = self.test_process_id {
            return (summary.process_id == pid && summary.is_shareable()).then_some(hwnd);
        }
        is_offered(&summary).then_some(hwnd)
    }

    /// The window an ID names if it is still that window, offered or not (dialogs and the IME's candidate window,
    /// which the server shows as children of an offered window).
    fn same_window(&self, id: u32) -> Option<HWND> {
        let entry = self.entries.get(&id)?;
        let hwnd = window::hwnd(entry.hwnd);
        let same = unsafe { IsWindow(Some(hwnd)) }.as_bool()
            && window::WindowSummary::of(hwnd).process_id == entry.process_id
            && window::process_creation_time(entry.process_id) == Some(entry.process_started);
        same.then_some(hwnd)
    }

    /// An ID and the description of a window shown as a child.
    pub fn child(&mut self, hwnd: HWND) -> Option<WindowInfo> {
        let summary = window::WindowSummary::of(hwnd);
        let started = window::process_creation_time(summary.process_id)?;
        let id = self.id(summary.hwnd, summary.process_id, started);
        Some(info(id, &summary))
    }

    /// An ID and the description of a window `list` would offer, for a window that came up after it was listed (W-126).
    pub fn offer(&mut self, hwnd: HWND) -> Option<WindowInfo> {
        let summary = window::WindowSummary::of(hwnd);
        if !is_offered(&summary) {
            return None;
        }
        let started = window::process_creation_time(summary.process_id)?;
        let id = self.id(summary.hwnd, summary.process_id, started);
        Some(info(id, &summary))
    }

    pub fn child_info(&self, id: u32) -> Option<WindowInfo> {
        let hwnd = self.same_window(id)?;
        Some(info(id, &window::WindowSummary::of(hwnd)))
    }

    /// A display or a window that `list` would offer.
    pub fn source(&self, id: u32) -> Option<Source> {
        if let Some((_, display)) = display_with_id(id) {
            #[cfg(test)]
            if self.test_process_id.is_some() && self.test_display_monitor != Some(display.monitor) {
                return None;
            }
            return Some(Source::Display(display.monitor));
        }
        self.window(id).map(|hwnd| Source::Window(window::value(hwnd)))
    }

    /// The displays, then the offered windows sorted like the Mac's list (by app, then title).
    pub fn list(&mut self) -> Vec<WindowInfo> {
        #[cfg(test)]
        let test_process_id = self.test_process_id;
        let mut windows = window::top_level_windows()
            .into_iter()
            .map(window::WindowSummary::of)
            .filter(|summary| {
                #[cfg(test)]
                if let Some(pid) = test_process_id {
                    return summary.process_id == pid && summary.is_shareable();
                }
                is_offered(summary)
            })
            .filter_map(|summary| {
                let started = window::process_creation_time(summary.process_id)?;
                let id = self.id(summary.hwnd, summary.process_id, started);
                Some((summary.hwnd, info(id, &summary)))
            })
            .collect::<Vec<_>>();
        mark_frontmost(&mut windows);
        let mut windows: Vec<WindowInfo> = windows.into_iter().map(|(_, info)| info).collect();
        windows.sort_by(|a, b| (&a.app_name, &a.title, a.window_id).cmp(&(&b.app_name, &b.title, b.window_id)));
        let displays = display::list()
            .into_iter()
            .enumerate()
            .filter(|(_, _display)| {
                #[cfg(test)]
                if self.test_process_id.is_some() && self.test_display_monitor != Some(_display.monitor) {
                    return false;
                }
                true
            })
            .map(|(index, display)| display_info(index, &display));
        displays.chain(windows).collect()
    }

    pub fn info(&self, id: u32) -> Option<WindowInfo> {
        if let Some((index, display)) = display_with_id(id) {
            return Some(display_info(index, &display));
        }
        let hwnd = self.window(id)?;
        Some(info(id, &window::WindowSummary::of(hwnd)))
    }

    /// Asks the window to close as its close button would (it may ask to save first).
    pub fn close(&self, id: u32) -> bool {
        self.window(id).is_some_and(window::close)
    }
}

fn display_with_id(id: u32) -> Option<(usize, Display)> {
    let index = (u32::MAX - id) as usize;
    // Far above any window ID the server will give.
    if index >= 64 {
        return None;
    }
    display::list().get(index).map(|display| (index, *display))
}

fn display_info(index: usize, display: &Display) -> WindowInfo {
    let r = display.frame;
    let pixels =
        Rect::new(f64::from(r.left), f64::from(r.top), f64::from(r.right - r.left), f64::from(r.bottom - r.top));
    WindowInfo {
        window_id: WindowInfo::display_window_id(index as u32),
        process_id: 0,
        bundle_id: None,
        app_name: crate::localization::text("display.entire_screen", &[]),
        // Device numbers grow large under Remote Desktop (`DISPLAY49`); the title counts like the list.
        title: crate::localization::text("display.title", &[("number", (index + 1).to_string())]),
        frame: to_points(pixels, display.scale),
        close_button_origin: None,
        close_button_bounds: None,
        button_background: None,
        display_id: Some(if display.number > 0 { display.number } else { index as u32 + 1 }),
        is_minimized: None,
        is_frontmost: None,
        is_input_blocked: None,
    }
}

/// Marks the offered window that is in front: the foreground window or, when that is a dialog of an offered window,
/// the nearest offered window in its owner chain. At most one window is marked.
fn mark_frontmost(windows: &mut [(usize, WindowInfo)]) {
    let chain = window::foreground_chain();
    let front = chain.iter().find_map(|hwnd| windows.iter().position(|(candidate, _)| candidate == hwnd));
    if let Some(index) = front {
        windows[index].1.is_frontmost = Some(true);
    }
}

fn is_offered(summary: &window::WindowSummary) -> bool {
    summary.is_shareable()
        && summary.process_id != std::process::id()
        && !summary.title.is_empty()
        && !SHELL_CLASSES.contains(&summary.class.as_str())
        && !is_own_app_window(summary)
}

/// A window of DeskMelt itself (a client on this PC, another server instance): offering it would let a client capture
/// itself, as the Mac server never offers `com.dmng.deskmelt.*` (G-75 D7). The executable path is read only for windows
/// that passed the cheaper checks.
fn is_own_app_window(summary: &window::WindowSummary) -> bool {
    window::process_path(summary.process_id).is_some_and(|path| dm_core::notification::is_own_app(&path))
}

/// Frame in points (DIPs): physical pixels divided by the scale of the window's monitor.
fn info(id: u32, summary: &window::WindowSummary) -> WindowInfo {
    let process_id = summary.app_process_id();
    // A bare UWP frame (no CoreWindow yet) names its app by property; its process is only ApplicationFrameHost.
    let app = summary.frame_app_user_model_id().map(|aumid| app::packaged(&aumid)).or_else(|| app::identity(process_id));
    let r = summary.frame;
    let pixels =
        Rect::new(f64::from(r.left), f64::from(r.top), f64::from(summary.width()), f64::from(summary.height()));
    WindowInfo {
        window_id: id,
        process_id: process_id as i32,
        bundle_id: app.as_ref().map(|app| app.id.clone()),
        app_name: app.map(|app| app.name).unwrap_or_else(|| summary.class.clone()),
        title: summary.title.clone(),
        frame: to_points(pixels, summary.scale()),
        close_button_origin: None,
        close_button_bounds: None,
        button_background: None,
        display_id: None,
        is_minimized: summary.is_minimized.then_some(true),
        is_frontmost: None,
        is_input_blocked: is_input_blocked(summary, process_id).then_some(true),
    }
}

/// Whether input the server injects is dropped before it reaches the window (UIPI, W-45): the window's process, or the
/// app inside a UWP frame, runs as administrator and the server does not.
fn is_input_blocked(summary: &window::WindowSummary, app_process_id: u32) -> bool {
    static SERVER_ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let server_elevated = *SERVER_ELEVATED.get_or_init(|| window::is_elevated(std::process::id()).unwrap_or(false));
    if server_elevated {
        return false;
    }
    let mut elevated = vec![window::is_elevated(summary.process_id)];
    if app_process_id != summary.process_id {
        elevated.push(window::is_elevated(app_process_id));
    }
    dm_core::input_reach::is_blocked(server_elevated, &elevated)
}
