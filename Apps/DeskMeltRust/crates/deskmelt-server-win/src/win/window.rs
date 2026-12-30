//! Top-level windows: what they are, where they are (physical pixels; the process is per-monitor DPI aware) and
//! whether the server offers them (`docs/windows-wise-token.md` §5.5).

use std::ffi::c_void;
use std::sync::Mutex;

use crate::close_button::{Cache, Change, Lookup, Miss, Shape};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, MAX_PATH, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE,
    RedrawWindow,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GA_ROOT, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW, GetForegroundWindow,
    GetParent, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    WS_EX_TOOLWINDOW, WS_THICKFRAME,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsZoomed, PostMessageW, SC_CLOSE, SW_MINIMIZE, SW_RESTORE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos, ShowWindow, WM_SYSCOMMAND,
};
use windows::core::{BOOL, w};

/// Makes window positions, sizes and input coordinates physical pixels on every monitor. Call before any window.
pub fn become_dpi_aware() -> windows::core::Result<()> {
    dm_win::dpi::become_aware()
}

pub fn hwnd(value: usize) -> HWND {
    HWND(value as *mut c_void)
}

pub fn value(hwnd: HWND) -> usize {
    hwnd.0 as usize
}

/// The foreground window followed by its owners (a dialog, then the window it belongs to), nearest first.
pub fn foreground_chain() -> Vec<usize> {
    let mut chain = Vec::new();
    let mut current = unsafe { GetForegroundWindow() };
    for _ in 0..16 {
        if current.is_invalid() {
            break;
        }
        chain.push(value(current));
        match unsafe { GetWindow(current, GW_OWNER) } {
            Ok(owner) if !owner.is_invalid() => current = owner,
            _ => break,
        }
    }
    chain
}

#[derive(Clone, Debug)]
pub struct WindowSummary {
    pub hwnd: usize,
    pub process_id: u32,
    pub thread_id: u32,
    pub class: String,
    pub title: String,
    /// The visible frame (without the invisible resize borders), physical pixels.
    pub frame: RECT,
    /// 96 at 100 %.
    pub dpi: u32,
    pub owner: usize,
    pub root_owner: usize,
    pub style: u32,
    pub ex_style: u32,
    pub is_visible: bool,
    pub is_cloaked: bool,
    pub is_minimized: bool,
}

impl WindowSummary {
    pub fn of(hwnd: HWND) -> Self {
        let mut process_id = 0;
        let thread_id = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
        let mut cloaked = 0u32;
        let is_cloaked = unsafe {
            DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, size_of::<u32>() as u32)
        }
        .is_ok()
            && cloaked != 0;
        Self {
            hwnd: value(hwnd),
            process_id,
            thread_id,
            class: class_name(hwnd),
            title: title(hwnd),
            frame: frame(hwnd),
            dpi: unsafe { GetDpiForWindow(hwnd) },
            owner: unsafe { GetWindow(hwnd, GW_OWNER) }.map_or(0, value),
            root_owner: value(unsafe { GetAncestor(hwnd, GA_ROOTOWNER) }),
            style: unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32,
            ex_style: unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32,
            is_visible: unsafe { IsWindowVisible(hwnd) }.as_bool(),
            is_cloaked,
            is_minimized: unsafe { IsIconic(hwnd) }.as_bool(),
        }
    }

    /// The process of the app the window shows: a UWP app (Settings, Calculator) runs in its own process inside a
    /// frame of ApplicationFrameHost, which owns the top-level window. While it is suspended or minimized the frame
    /// may be empty; then the frame's process.
    pub fn app_process_id(&self) -> u32 {
        if self.class != "ApplicationFrameWindow" {
            return self.process_id;
        }
        self.hosted_process_id().unwrap_or(self.process_id)
    }

    /// The process that owns the CoreWindow inside an ApplicationFrameWindow; None when the frame has none (yet).
    fn hosted_process_id(&self) -> Option<u32> {
        let core = unsafe { FindWindowExW(Some(hwnd(self.hwnd)), None, w!("Windows.UI.Core.CoreWindow"), None) }.ok()?;
        let mut process_id = 0;
        unsafe { GetWindowThreadProcessId(core, Some(&mut process_id)) };
        (process_id != 0).then_some(process_id)
    }

    /// The user model ID of the app an ApplicationFrameWindow shows when its CoreWindow is missing, from the frame's own
    /// `System.AppUserModel.ID` property. A window that a toast activation opened for a stopped UWP app is such a bare
    /// frame (measured 2026-11-16 with Calculator: no CoreWindow child, the property set), so its process alone says only
    /// "ApplicationFrameHost". None for other windows and for frames that have a CoreWindow.
    pub fn frame_app_user_model_id(&self) -> Option<String> {
        if self.class != "ApplicationFrameWindow" || self.hosted_process_id().is_some() {
            return None;
        }
        window_app_user_model_id(hwnd(self.hwnd))
    }

    pub fn scale(&self) -> f64 {
        f64::from(self.dpi.max(96)) / 96.0
    }

    pub fn width(&self) -> i32 {
        self.frame.right - self.frame.left
    }

    pub fn height(&self) -> i32 {
        self.frame.bottom - self.frame.top
    }

    /// The Alt+Tab rule plus the Mac server's size limit: visible, not cloaked (another virtual desktop, a suspended
    /// UWP app), no owner, not a tool window, at least 50 x 50 points.
    pub fn is_shareable(&self) -> bool {
        let minimum = 50.0 * self.scale();
        self.is_visible
            && !self.is_cloaked
            && self.owner == 0
            && self.ex_style & WS_EX_TOOLWINDOW.0 == 0
            && (f64::from(self.width()) >= minimum || self.is_minimized)
            && (f64::from(self.height()) >= minimum || self.is_minimized)
    }
}

pub fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

pub fn title(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Asks the window (of any process) to paint itself again, frame and children too: a capture whose frames stopped
/// coming because the window is still gets one more.
pub fn repaint(hwnd: HWND) {
    let _ = unsafe { RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN) };
}

/// The visible frame; `GetWindowRect` would include the invisible resize borders of Windows 10 and 11.
pub fn frame(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
    };
    let insets = INSETS.lock().unwrap().iter().find(|(window, _)| *window == value(hwnd)).map(|(_, insets)| *insets);
    if let Some(insets) = insets {
        rect.left += insets.left;
        rect.top += insets.top;
        rect.right -= insets.right;
        rect.bottom -= insets.bottom;
    }
    rect
}

/// Frames, as the client was last told, of the windows it places over their parent's (dialogs, the IME's
/// candidates): the client's window follows the remote one late, so input to it maps onto where it shows it.
static PLACED: Mutex<Vec<(usize, RECT)>> = Mutex::new(Vec::new());

/// Starts keeping the frame the client was last told for `hwnd`, as it is now, or stops.
pub fn set_placed_by_client(hwnd: HWND, is_placed: bool) {
    let frame = is_placed.then(|| frame(hwnd));
    let mut list = PLACED.lock().unwrap();
    list.retain(|(window, _)| *window != value(hwnd));
    if let Some(frame) = frame {
        list.push((value(hwnd), frame));
    }
}

/// The client was just told the frame of `hwnd` (`windowChanged`).
pub fn note_frame_sent(hwnd: HWND) {
    let current = frame(hwnd);
    if let Some((_, sent)) = PLACED.lock().unwrap().iter_mut().find(|(window, _)| *window == value(hwnd)) {
        *sent = current;
    }
}

/// The client was just told that `hwnd` is `size` pixels across, at the top-left of its frame now (`windowChanged`
/// for a window whose size is that of its picture, not of the window).
pub fn note_frame_sent_as(hwnd: HWND, (width, height): (i32, i32)) {
    let current = frame(hwnd);
    let sent = RECT { left: current.left, top: current.top, right: current.left + width, bottom: current.top + height };
    if let Some((_, placed)) = PLACED.lock().unwrap().iter_mut().find(|(window, _)| *window == value(hwnd)) {
        *placed = sent;
    }
}

/// For a window the client places over its parent's, the frame it shows it at.
pub fn placed_frame(hwnd: HWND) -> Option<RECT> {
    PLACED.lock().unwrap().iter().find(|(window, _)| *window == value(hwnd)).map(|(_, frame)| *frame)
}

/// Pixels left out of windows' frames from each edge, for the streams that show only part of a window.
static INSETS: Mutex<Vec<(usize, RECT)>> = Mutex::new(Vec::new());

/// From now on `frame` (and so the window's `WindowInfo` and the positions of its input) leaves out `insets` of
/// `hwnd`, or nothing again: a stream showing only the opaque part of the IME's window (W-36).
pub fn set_insets(hwnd: HWND, insets: Option<RECT>) {
    let mut list = INSETS.lock().unwrap();
    list.retain(|(window, _)| *window != value(hwnd));
    if let Some(insets) = insets {
        list.push((value(hwnd), insets));
    }
}

pub fn is_top_level(hwnd: HWND) -> bool {
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    root == hwnd
}

/// All top-level windows, front to back.
pub fn top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        unsafe { (*(list.0 as *mut Vec<usize>)).push(value(hwnd)) };
        TRUE
    }
    let mut list: Vec<usize> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut list as *mut Vec<usize> as isize)) };
    list.into_iter().map(hwnd).collect()
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open_process(process_id: u32) -> Option<ProcessHandle> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }.ok().map(ProcessHandle)
}

/// The executable's full path, or None for processes this one may not query.
pub fn process_path(process_id: u32) -> Option<String> {
    let process = open_process(process_id)?;
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// The `System.AppUserModel.ID` property of a window (None when it has none, or COM is not initialized on this thread).
fn window_app_user_model_id(window: HWND) -> Option<String> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    const APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    // Any thread may list the windows: make COM usable on it, balanced below (a thread that already runs an apartment
    // of another kind answers with an error that does not matter, COM is usable there).
    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { windows::Win32::System::Com::CoUninitialize() };
            }
        }
    }
    let _com = ComGuard(unsafe {
        windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED)
    }
    .is_ok());
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(window) }.ok()?;
    let mut value = unsafe { store.GetValue(&APP_USER_MODEL_ID) }.ok()?;
    let text = unsafe { PropVariantToStringAlloc(&value) }.ok().and_then(|text| {
        let owned = unsafe { text.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(text.0.cast())) };
        owned
    });
    unsafe {
        let _ = PropVariantClear(&mut value);
    }
    text.filter(|text| !text.is_empty())
}

/// The app user model ID of a packaged process (Microsoft Store apps such as Notepad or Terminal), None for others.
pub fn app_user_model_id(process_id: u32) -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    let process = open_process(process_id)?;
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    let result =
        unsafe { GetApplicationUserModelId(process.0, &mut length, Some(windows::core::PWSTR(buffer.as_mut_ptr()))) };
    if result.is_err() || length == 0 {
        return None;
    }
    let text = &buffer[..(length as usize).min(buffer.len())];
    let end = text.iter().position(|&unit| unit == 0).unwrap_or(text.len());
    Some(String::from_utf16_lossy(&text[..end]))
}

/// Whether the process runs as administrator: a server without elevation cannot send it input (UIPI).
pub fn is_elevated(process_id: u32) -> Option<bool> {
    let process = open_process(process_id)?;
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) }.ok()?;
    let token = ProcessHandle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        )
    }
    .ok()?;
    Some(elevation.TokenIsElevated != 0)
}

/// Whether input the server injects is dropped before it reaches a window (UIPI, W-45): the window's process, or the app
/// inside a UWP frame, runs as administrator and the server does not.
pub fn is_input_blocked(process_id: u32, app_process_id: u32) -> bool {
    static SERVER_ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let server_elevated = *SERVER_ELEVATED.get_or_init(|| is_elevated(std::process::id()).unwrap_or(false));
    if server_elevated {
        return false;
    }
    let mut elevated = vec![is_elevated(process_id)];
    if app_process_id != process_id {
        elevated.push(is_elevated(app_process_id));
    }
    dm_core::input_reach::is_blocked(server_elevated, &elevated)
}

/// `is_input_blocked` for a window right before input goes to it (W-136): by its own process only, which is the one UIPI
/// looks at.
pub fn blocks_input(window: HWND) -> bool {
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process_id)) };
    process_id != 0 && is_input_blocked(process_id, process_id)
}

/// When the process started (100 ns units since 1601): with the process ID it names one process, as IDs are reused.
pub fn process_creation_time(process_id: u32) -> Option<u64> {
    let process = open_process(process_id)?;
    let (mut creation, mut exit, mut kernel, mut user) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(process.0, &mut creation, &mut exit, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(creation.dwHighDateTime) << 32 | u64::from(creation.dwLowDateTime))
}

/// `(pseudo_hwnd, process_id)` of `PseudoConsoleWindow` hosts whose owner or parent is one of `targets`
/// (Windows Terminal tabs, including consoles handed off from outside Terminal's own process tree, W-31).
pub fn hosted_console_processes(targets: &[usize]) -> Vec<(usize, u32)> {
    struct Search<'a> {
        targets: &'a [usize],
        processes: Vec<(usize, u32)>,
    }
    unsafe extern "system" fn collect(hwnd: HWND, parameter: LPARAM) -> BOOL {
        let search = unsafe { &mut *(parameter.0 as *mut Search<'_>) };
        let owner = unsafe { GetWindow(hwnd, GW_OWNER) }.map_or(0, value);
        let parent = unsafe { GetParent(hwnd) }.map_or(0, value);
        let matches_target = (owner != 0 && search.targets.contains(&owner))
            || (parent != 0 && search.targets.contains(&parent));
        if matches_target && class_name(hwnd) == "PseudoConsoleWindow" {
            let mut process_id = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process_id)) };
            if process_id != 0 {
                search.processes.push((value(hwnd), process_id));
            }
        }
        TRUE
    }
    if targets.is_empty() {
        return Vec::new();
    }
    let mut search = Search { targets, processes: Vec::new() };
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut search as *mut Search<'_> as isize)) };
    search.processes
}

#[repr(C)]
struct ProcessEntry32W {
    size: u32,
    usage: u32,
    process_id: u32,
    default_heap_id: usize,
    module_id: u32,
    threads: u32,
    parent_process_id: u32,
    pri_class_base: i32,
    flags: u32,
    exe_file: [u16; MAX_PATH as usize],
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<ProcessEntry32W>() == 568);

const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;

unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> HANDLE;
    fn Process32FirstW(snapshot: HANDLE, entry: *mut ProcessEntry32W) -> BOOL;
    fn Process32NextW(snapshot: HANDLE, entry: *mut ProcessEntry32W) -> BOOL;
}

/// Snapshot of live processes (`pid`, `parent_pid`, `started`) from Toolhelp32 and `GetProcessTimes`.
pub fn process_snapshot() -> Vec<crate::audio::ProcessNode> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_invalid() {
        return Vec::new();
    }
    let _guard = ProcessHandle(snapshot);
    let mut entry: ProcessEntry32W = unsafe { std::mem::zeroed() };
    entry.size = size_of::<ProcessEntry32W>() as u32;
    let mut nodes = Vec::new();
    let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) }.as_bool();
    while ok {
        let pid = entry.process_id;
        nodes.push(crate::audio::ProcessNode {
            pid,
            parent_pid: entry.parent_process_id,
            started: (pid != 0).then(|| process_creation_time(pid)).flatten(),
        });
        entry.size = size_of::<ProcessEntry32W>() as u32;
        ok = unsafe { Process32NextW(snapshot, &mut entry) }.as_bool();
    }
    nodes
}

/// Resizes so that the visible frame (without the invisible resize borders) is `width` x `height` physical pixels. The
/// top-left corner stays, or goes to `origin` (a visible frame's corner) when that is given. A maximized window is
/// restored first.
pub fn resize(hwnd: HWND, width: i32, height: i32, origin: Option<(i32, i32)>) {
    restore_if_zoomed(hwnd);
    let visible = frame(hwnd);
    let mut outer = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut outer) }.is_err() {
        return;
    }
    let extra_width = (outer.right - outer.left) - (visible.right - visible.left);
    let extra_height = (outer.bottom - outer.top) - (visible.bottom - visible.top);
    // The outer window moves by as much as the visible frame's corner has to.
    let (x, y, flags) = match origin {
        Some((left, top)) => (outer.left + left - visible.left, outer.top + top - visible.top, SWP_NOZORDER | SWP_NOACTIVATE),
        None => (0, 0, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE),
    };
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, width + extra_width, height + extra_height, flags) };
}

fn restore_if_zoomed(hwnd: HWND) {
    if unsafe { IsZoomed(hwnd) }.as_bool() {
        let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
    }
}

/// Where `resize_to_points` moved a window from, so that it goes back when the window gets its own size again (I-39).
#[derive(Clone, Copy, Default)]
pub struct Placement {
    /// The corner the window had before it had to be moved into the work area.
    home: Option<(i32, i32)>,
    /// The corner it was moved to: a window found elsewhere was moved by somebody else, and `home` is forgotten.
    placed: Option<(i32, i32)>,
}

/// `resizeWindow` for a window of `size` points: see `dm_core::window::resize_target` for what is left alone and what
/// the size is limited to, and `dm_core::window::fit_origin` for how the window is moved into the work area.
pub fn resize_to_points(hwnd: HWND, size: (f64, f64), placement: &mut Placement) {
    let summary = WindowSummary::of(hwnd);
    let Some(info) = monitor_info(hwnd) else {
        return;
    };
    let is_resizable = summary.style & WS_THICKFRAME.0 != 0;
    let is_full_screen = is_full_screen(hwnd, &summary, &info);
    let work = (info.rcWork.right - info.rcWork.left, info.rcWork.bottom - info.rcWork.top);
    let Some(target) = dm_core::window::resize_target(size, summary.scale(), is_resizable, is_full_screen, work) else {
        return;
    };
    // Even sizes, so that a window captured at its own size is not scaled by a pixel (`dm_core::even_window`).
    let (width, height) = dm_core::even_window::even_request(target);
    // Where the window is once it is restored: that is the place to keep, or to move from.
    restore_if_zoomed(hwnd);
    let visible = frame(hwnd);
    let origin = (visible.left, visible.top);
    if placement.placed.is_some_and(|placed| (placed.0 - origin.0).abs() > 2 || (placed.1 - origin.1).abs() > 2) {
        *placement = Placement::default();
    }
    let area = (info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom);
    let (target, home) = dm_core::window::fit_origin(origin, (width, height), area, placement.home);
    *placement = Placement { home, placed: home.map(|_| target) };
    resize(hwnd, width, height, (target != origin).then_some(target));
}

fn monitor_info(hwnd: HWND) -> Option<MONITORINFO> {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool().then_some(info)
}

/// Covers its whole monitor without being maximized (maximized windows stop at the taskbar).
fn is_full_screen(hwnd: HWND, summary: &WindowSummary, info: &MONITORINFO) -> bool {
    !unsafe { IsZoomed(hwnd) }.as_bool()
        && summary.width() >= info.rcMonitor.right - info.rcMonitor.left
        && summary.height() >= info.rcMonitor.bottom - info.rcMonitor.top
}

/// Snapped to an edge or a corner of the screen (Snap layouts): its size belongs to the layout.
fn is_arranged(hwnd: HWND) -> bool {
    use std::sync::OnceLock;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type IsWindowArranged = unsafe extern "system" fn(HWND) -> BOOL;
    // Not in every user32: looked up, so that the server still starts where it is missing.
    static FUNCTION: OnceLock<Option<IsWindowArranged>> = OnceLock::new();
    let function = FUNCTION.get_or_init(|| {
        let module = unsafe { GetModuleHandleW(w!("user32.dll")) }.ok()?;
        let address = unsafe { GetProcAddress(module, windows::core::s!("IsWindowArranged")) }?;
        Some(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, IsWindowArranged>(address) })
    });
    function.is_some_and(|function| unsafe { function(hwnd) }.as_bool())
}

/// Whether the server may change the window's size by itself (`dm_core::even_window`): the user can resize it, and it
/// is not maximized, minimized, full screen, snapped or being dragged.
pub fn may_resize_by_itself(hwnd: HWND) -> bool {
    let summary = WindowSummary::of(hwnd);
    summary.style & WS_THICKFRAME.0 != 0
        && !summary.is_minimized
        && !unsafe { IsZoomed(hwnd) }.as_bool()
        && monitor_info(hwnd).is_some_and(|info| !is_full_screen(hwnd, &summary, &info))
        && !is_arranged(hwnd)
        && !is_moving_or_sizing(hwnd)
}

/// Resizes the visible frame to what `decide` makes of its size right now (`None`: left as it is), keeping its top-left
/// corner. One at a time for the whole server, so that two streams of one window cannot both read the old frame and
/// both change it (W-123, review 88e8c73..c31532d, Codex R8). Returns the size given.
pub fn resize_unless_changed(hwnd: HWND, decide: impl FnOnce((i32, i32)) -> Option<(i32, i32)>) -> Option<(i32, i32)> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let visible = frame(hwnd);
    let (width, height) = decide((visible.right - visible.left, visible.bottom - visible.top))?;
    resize(hwnd, width, height, None);
    Some((width, height))
}

pub fn set_minimized(hwnd: HWND, is_minimized: bool) {
    // A stale catalog badge must not restore a window that is already maximized.
    if !is_minimized && !unsafe { IsIconic(hwnd) }.as_bool() {
        return;
    }
    let _ = unsafe { ShowWindow(hwnd, if is_minimized { SW_MINIMIZE } else { SW_RESTORE }) };
}

/// Restores only minimized windows, leaving maximized windows alone, before a new capture is made.
pub fn restore_minimized(hwnd: HWND) -> bool {
    if !unsafe { IsIconic(hwnd) }.as_bool() {
        return true;
    }
    set_minimized(hwnd, false);
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let summary = WindowSummary::of(hwnd);
        if !summary.is_minimized && summary.width() > 0 && summary.height() > 0 {
            return true;
        }
    }
    false
}

/// Asks the window to close as its close button would (it may ask to save first).
pub fn close(hwnd: HWND) -> bool {
    unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)) }.is_ok()
}

/// Moves the window so that its visible frame's top-left corner is at (`left`, `top`) in physical pixels.
pub fn move_visible(hwnd: HWND, left: i32, top: i32) {
    let visible = frame(hwnd);
    let mut outer = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut outer) }.is_err() {
        return;
    }
    let (x, y) = (left + outer.left - visible.left, top + outer.top - visible.top);
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Whether the window's thread is in Windows' move or size loop (a title bar or border drag).
pub fn is_moving_or_sizing(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GUI_INMOVESIZE, GUITHREADINFO, GetGUIThreadInfo};
    let thread = unsafe { GetWindowThreadProcessId(hwnd, None) };
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok() && info.flags.0 & GUI_INMOVESIZE.0 != 0
}

/// A verified, usable close button, relative to the visible capture frame, in DIPs.
/// Never called with the registry mutex held, and never while building the whole catalog.
pub fn close_button_bounds(hwnd: HWND, expected: &dm_protocol::WindowInfo) -> Option<dm_protocol::Rect> {
    static VERIFIED: Mutex<Cache> = Mutex::new(Cache::new());
    let before = WindowSummary::of(hwnd);
    let before_shape = close_button_shape(hwnd, &before, expected.window_id);
    let available = close_button_available(hwnd, &before, before_shape, expected);
    let cached = if available.is_ok() && before_shape.matches_size(expected.frame.size) {
        VERIFIED.lock().unwrap().lookup(value(hwnd), before_shape)
    } else { None };
    // Every lookup still checks current availability, including modal disabling. No OS messages on a cache hit.
    let mut result = available.and_then(|()| match cached {
        Some(Lookup::Found(bounds)) => Ok(bounds),
        Some(Lookup::Absent) => Err(Miss::Definite("close button absent for this shape")),
        None => probe_close_button(hwnd, expected, &before),
    });
    // A modal dialog or resize may have arrived while another process handled the query.
    let after = WindowSummary::of(hwnd);
    let shape = close_button_shape(hwnd, &after, expected.window_id);
    let available_after = close_button_available(hwnd, &after, shape, expected);
    if let Err(miss) = available_after {
        result = Err(miss);
    } else if before_shape != shape || (before.frame != after.frame && cached.is_none()) {
        result = Err(Miss::Transient("geometry changed during the query"));
    }
    // Position-only changes preserve relative bounds, but an outdated described size must never reuse them.
    let may_reuse = available.is_ok() && available_after.is_ok() && shape.matches_size(expected.frame.size);
    if !may_reuse && !matches!(result, Err(Miss::Definite(_))) {
        result = Err(Miss::Transient("described size differs from the window"));
    }
    // No OS calls or log writes while the shared cache is borrowed.
    // A stable cache hit needs no resolution/log rewrite and must not replace the original miss diagnostic.
    if cached.is_some() && may_reuse && before_shape == shape { return result.ok(); }
    let resolution = VERIFIED.lock().unwrap().resolve(value(hwnd), shape, result, may_reuse);
    match resolution.change {
        Some(Change::Miss { reason, kept }) => crate::log!("close button of window {:#x}: {reason}{}", value(hwnd),
            if kept { " (kept the last verified one)" } else { "" }),
        Some(Change::Found) => crate::log!("close button of window {:#x} found", value(hwnd)),
        None => {}
    }
    resolution.bounds
}

fn close_button_shape(hwnd: HWND, summary: &WindowSummary, window_id: u32) -> Shape {
    Shape {
        width: summary.width(), height: summary.height(), dpi: summary.dpi,
        is_zoomed: unsafe { IsZoomed(hwnd) }.as_bool(), process_id: summary.process_id,
        app_process_id: summary.app_process_id(), window_id,
    }
}

fn close_button_available(hwnd: HWND, summary: &WindowSummary, shape: Shape, expected: &dm_protocol::WindowInfo) -> Result<(), Miss> {
    if !unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hwnd) }.as_bool() {
        return Err(Miss::Definite("window disabled"));
    }
    if summary.is_minimized { return Err(Miss::Definite("window minimized")); }
    if !summary.is_visible || summary.is_cloaked { return Err(Miss::Definite("window hidden")); }
    if shape.app_process_id as i32 != expected.process_id { return Err(Miss::Definite("window process changed")); }
    if shape.width <= 0 || shape.height <= 0 { return Err(Miss::Definite("empty window frame")); }
    Ok(())
}

fn probe_close_button(hwnd: HWND, expected: &dm_protocol::WindowInfo, before: &WindowSummary) -> Result<dm_protocol::Rect, Miss> {
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::HTCLOSE;
    let scale = before.scale();
    let visible = before.frame;
    let expected_frame = expected.frame;
    if (f64::from(visible.left) / scale - expected_frame.origin.x).abs() > 0.5
        || (f64::from(visible.top) / scale - expected_frame.origin.y).abs() > 0.5
        || !close_button_shape(hwnd, before, expected.window_id).matches_size(expected_frame.size) {
        return Err(Miss::Transient("described frame differs from the window"));
    }
    // A hung/custom title bar must not consume 200 separate 20-ms waits on every retry.
    let deadline = Instant::now() + Duration::from_millis(250);
    let is_close = |x, y| caption_hit(hwnd, x, y, deadline).map(|hit| hit == HTCLOSE as isize);
    let result = match reported_close_button(hwnd, before, &is_close) {
        Err(Miss::Definite(_)) => scan_close_button(before, &is_close),
        other => other,
    };
    let button = match result {
        Err(Miss::Definite(_)) => automation_close_button(hwnd, before)?,
        other => other?,
    };
    Ok(dm_protocol::Rect::new(f64::from(button.left-visible.left)/scale, f64::from(button.top-visible.top)/scale,
        f64::from(button.right-button.left)/scale, f64::from(button.bottom-button.top)/scale))
}

fn caption_hit(hwnd: HWND, x: i32, y: i32, deadline: std::time::Instant) -> Result<isize, Miss> {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, WM_NCHITTEST};
    let (x, y) = (i16::try_from(x).map_err(|_| Miss::Transient("caption coordinates out of range"))?,
        i16::try_from(y).map_err(|_| Miss::Transient("caption coordinates out of range"))?);
    let timeout = deadline.saturating_duration_since(std::time::Instant::now()).as_millis().min(20) as u32;
    if timeout == 0 { return Err(Miss::Transient("caption query budget exhausted")); }
    let point = u32::from(x as u16) | (u32::from(y as u16) << 16);
    let mut hit = 0usize;
    if unsafe { SendMessageTimeoutW(hwnd, WM_NCHITTEST, WPARAM(0), LPARAM(point as isize),
        SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT, timeout, Some(&mut hit)) }.0 == 0 {
        return Err(Miss::Transient("close hit test timed out or failed"));
    }
    Ok(hit as isize)
}

/// Query failures are transient, not proof that this window permanently lacks a close control.
fn caption_uia<T>(deadline: std::time::Instant, query: impl FnOnce() -> windows::core::Result<T>) -> Result<T, Miss> {
    if std::time::Instant::now() >= deadline { return Err(Miss::Transient("caption automation budget exhausted")); }
    query().map_err(|_| Miss::Transient("caption automation query failed"))
}

fn automation_close_button(hwnd: HWND, before: &WindowSummary) -> Result<RECT, Miss> {
    use std::time::{Duration, Instant};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, CoCreateInstance, COINIT_MULTITHREADED, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation, IUIAutomation2, TreeScope_Children, TreeScope_Descendants,
        UIA_ControlTypePropertyId, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId, UIA_TitleBarControlTypeId};
    use windows::core::Interface;
    // The follower already uses MTA. Balance even S_FALSE, and fail safely on an incompatible caller apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map_err(|_| Miss::Transient("caption automation COM unavailable"))?;
    struct Com;
    impl Drop for Com { fn drop(&mut self) { unsafe { CoUninitialize(); } } }
    let _com = Com;
    let deadline = Instant::now() + Duration::from_millis(500);
    let automation = caption_uia(deadline, || unsafe {
        let automation: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        automation.SetConnectionTimeout(100)?;
        automation.SetTransactionTimeout(100)?;
        automation.cast::<IUIAutomation>()
    })?;
    let root = caption_uia(deadline, || unsafe { automation.ElementFromHandle(hwnd) })?;
    let button = caption_uia(deadline, || unsafe { automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0)) })?;
    let close_id = caption_uia(deadline, || unsafe { automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("Close")) })?;
    let close = caption_uia(deadline, || unsafe { automation.CreateAndCondition(&button, &close_id) })?;
    let titlebar = caption_uia(deadline, || unsafe { automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_TitleBarControlTypeId.0)) })?;
    let condition = caption_uia(deadline, || unsafe { automation.CreateOrCondition(&close, &titlebar) })?;
    // No broad enumeration of every page/content button, or the whole desktop.
    let elements = caption_uia(deadline, || unsafe { root.FindAll(TreeScope_Descendants, &condition) })?;
    let walker = caption_uia(deadline, || unsafe { automation.ControlViewWalker() })?;
    let count = caption_uia(deadline, || unsafe { elements.Length() })?;
    if count > 32 { return Err(Miss::Transient("too many caption automation candidates")); }
    for index in 0..count {
        let element = caption_uia(deadline, || unsafe { elements.GetElement(index) })?;
        let kind = caption_uia(deadline, || unsafe { element.CurrentControlType() })?;
        if kind == UIA_ButtonControlTypeId {
            let parent = caption_uia(deadline, || unsafe { walker.GetParentElement(&element) })?;
            let titlebar_child = caption_uia(deadline, || unsafe { parent.CurrentControlType() })? == UIA_TitleBarControlTypeId;
            if let Some(bounds) = automation_button(hwnd, before, &element, titlebar_child, false, deadline)? { return Ok(bounds); }
        } else if kind == UIA_TitleBarControlTypeId {
            let children = caption_uia(deadline, || unsafe { element.FindAll(TreeScope_Children, &button) })?;
            let count = caption_uia(deadline, || unsafe { children.Length() })?;
            if count > 16 { return Err(Miss::Transient("too many titlebar automation buttons")); }
            let mut rightmost = None;
            for child in 0..count {
                let element = caption_uia(deadline, || unsafe { children.GetElement(child) })?;
                let bounds = caption_uia(deadline, || unsafe { element.CurrentBoundingRectangle() })?;
                if bounds.right > bounds.left && rightmost.as_ref().is_none_or(|(right, _)| bounds.right > *right) {
                    rightmost = Some((bounds.right, element));
                }
            }
            if let Some((_, element)) = rightmost
                && let Some(bounds) = automation_button(hwnd, before, &element, true, true, deadline)? { return Ok(bounds); }
        }
    }
    Err(Miss::Definite("no verified close control in UI Automation"))
}

fn automation_button(hwnd: HWND, before: &WindowSummary,
    element: &windows::Win32::UI::Accessibility::IUIAutomationElement,
    is_titlebar_child: bool, is_rightmost: bool, deadline: std::time::Instant) -> Result<Option<RECT>, Miss> {
    use crate::close_button::{AutomationButton, automation_candidate};
    use windows::Win32::UI::Accessibility::{IUIAutomationInvokePattern, UIA_InvokePatternId, UIA_IsInvokePatternAvailablePropertyId};
    let bounds = caption_uia(deadline, || unsafe { element.CurrentBoundingRectangle() })?;
    let process_id = caption_uia(deadline, || unsafe { element.CurrentProcessId() })? as u32;
    let id = caption_uia(deadline, || unsafe { element.CurrentAutomationId() })?;
    let enabled = caption_uia(deadline, || unsafe { element.CurrentIsEnabled() })?.as_bool();
    let offscreen = caption_uia(deadline, || unsafe { element.CurrentIsOffscreen() })?.as_bool();
    let available = caption_uia(deadline, || unsafe { element.GetCurrentPropertyValue(UIA_IsInvokePatternAvailablePropertyId) })?;
    let has_invoke = bool::try_from(&available).map_err(|_| Miss::Transient("caption invoke availability unavailable"))?;
    if has_invoke {
        // Retrieve the pattern to verify its existence. Never call Invoke.
        let _ = caption_uia(deadline, || unsafe { element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) })?;
    }
    let scale = before.scale();
    let relative = dm_protocol::Rect::new((f64::from(bounds.left)-f64::from(before.frame.left))/scale,
        (f64::from(bounds.top)-f64::from(before.frame.top))/scale,
        (f64::from(bounds.right)-f64::from(bounds.left))/scale, (f64::from(bounds.bottom)-f64::from(bounds.top))/scale);
    let Some(candidate) = automation_candidate(AutomationButton { bounds: relative, process_id,
        has_close_id: id == "Close", is_titlebar_child, is_rightmost,
        is_enabled: enabled, is_offscreen: offscreen, has_invoke },
        dm_protocol::Size::new(f64::from(before.width())/scale, f64::from(before.height())/scale),
        before.process_id, before.app_process_id()) else { return Ok(None) };
    let x = (i64::from(bounds.left) + (i64::from(bounds.right)-i64::from(bounds.left))/2) as i32;
    let y = (i64::from(bounds.top) + (i64::from(bounds.bottom)-i64::from(bounds.top))/2) as i32;
    if !candidate.accepts_hit(caption_hit(hwnd, x, y, deadline)?) { return Ok(None); }
    let relative = candidate.bounds;
    Ok(Some(RECT { left: before.frame.left + (relative.origin.x*scale).round() as i32,
        top: before.frame.top + (relative.origin.y*scale).round() as i32,
        right: before.frame.left + ((relative.origin.x+relative.size.width)*scale).round() as i32,
        bottom: before.frame.top + ((relative.origin.y+relative.size.height)*scale).round() as i32 }))
}

fn reported_close_button(hwnd: HWND, before: &WindowSummary, is_close: &impl Fn(i32, i32) -> Result<bool, Miss>) -> Result<RECT, Miss> {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, TITLEBARINFOEX, WM_GETTITLEBARINFOEX};
    let visible = before.frame;
    let mut info = TITLEBARINFOEX { cbSize: size_of::<TITLEBARINFOEX>() as u32, ..Default::default() };
    let ok = unsafe { SendMessageTimeoutW(hwnd, WM_GETTITLEBARINFOEX, WPARAM(0), LPARAM(&mut info as *mut _ as isize),
        SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT, 50, None) };
    if ok.0 == 0 { return Err(Miss::Transient("titlebar query timed out or failed")); }
    if info.rgstate[5] & (0x8000 | 0x10000 | 1) != 0 { return Err(Miss::Definite("close button unavailable")); }
    let button = info.rgrect[5];
    if button.right <= button.left || button.bottom <= button.top { return Err(Miss::Definite("close button absent")); }
    let (left, top, right, bottom) = (button.left.max(visible.left), button.top.max(visible.top), button.right.min(visible.right), button.bottom.min(visible.bottom));
    if right <= left || bottom <= top { return Err(Miss::Definite("close button outside the visible frame")); }
    let (centre_x, centre_y) = (left + (right-left)/2, top + (bottom-top)/2);
    for (x, y) in [(centre_x, centre_y), (left+1, top+1), (right-2, bottom-2)] {
        if !is_close(x, y)? { return Err(Miss::Definite("close hit test returned another target")); }
    }
    // Preserve the existing verified provider-margin expansion; a failed expansion keeps the verified provider box.
    let (width, height) = (right - left, bottom - top);
    let widened = (|| {
        let wide_left = extend_hit(left, (left - width).max(visible.left), |x| is_close(x, centre_y).ok())?;
        let wide_right = extend_hit(right - 1, (right - 1 + width).min(visible.right - 1), |x| is_close(x, centre_y).ok())? + 1;
        let wide_top = extend_hit(top, (top - height).max(visible.top), |y| is_close(centre_x, y).ok())?;
        let wide_bottom = extend_hit(bottom - 1, (bottom - 1 + height).min(visible.bottom - 1), |y| is_close(centre_x, y).ok())? + 1;
        for (x, y) in [(wide_left, wide_top), (wide_right - 1, wide_top), (wide_left, wide_bottom - 1), (wide_right - 1, wide_bottom - 1)] {
            if is_close(x, y) != Ok(true) { return None; }
        }
        Some(RECT { left: wide_left, top: wide_top, right: wide_right, bottom: wide_bottom })
    })();
    Ok(widened.unwrap_or(RECT { left, top, right, bottom }))
}

fn scan_close_button(before: &WindowSummary, is_close: &impl Fn(i32, i32) -> Result<bool, Miss>) -> Result<RECT, Miss> {
    let visible = before.frame;
    let scale = before.scale();
    let pixels = |dip: f64| (dip * scale).round().max(1.0) as i32;
    let start = visible.right.saturating_sub(2);
    let limit = visible.left.max(visible.right.saturating_sub(pixels(200.0)));
    if start < limit { return Err(Miss::Definite("empty caption scan")); }
    for dip in [1.0, 8.0, 16.0, 24.0] {
        let y = visible.top.saturating_add(pixels(dip));
        if y >= visible.bottom { continue; }
        let mut failure = None;
        let seed = dm_core::window::first_hit(start, limit, -pixels(4.0), |x| match is_close(x, y) {
            Ok(hit) => Some(hit),
            Err(miss) => { failure = Some(miss); None }
        });
        if let Some(miss) = failure { return Err(miss); }
        if let Some(x) = seed {
            return scanned_close_rect(visible, scale, x, y, is_close);
        }
    }
    Err(Miss::Definite("no close hit in caption scan"))
}

fn scanned_close_rect(visible: RECT, scale: f64, x: i32, y: i32,
    is_close: &impl Fn(i32, i32) -> Result<bool, Miss>) -> Result<RECT, Miss> {
    let reach = (120.0 * scale).round().max(1.0) as i32;
    // Keep a timeout distinct from a definite geometric mismatch, including during binary edge searches.
    let mut failure = None;
    let mut extend = |inside, limit, horizontal| {
        let result = extend_hit(inside, limit, |coordinate| {
            match if horizontal { is_close(coordinate, y) } else { is_close(x, coordinate) } {
                Ok(hit) => Some(hit),
                Err(miss) => { failure = Some(miss); None }
            }
        });
        result.ok_or_else(|| failure.unwrap_or(Miss::Transient("caption edge query failed")))
    };
    let left = extend(x, visible.left.max(x.saturating_sub(reach)), true)?;
    let right = extend(x, (visible.right - 1).min(x.saturating_add(reach)), true)? + 1;
    let top = extend(y, visible.top.max(y.saturating_sub(reach)), false)?;
    let bottom = extend(y, (visible.bottom - 1).min(y.saturating_add(reach)), false)? + 1;
    if right <= left || bottom <= top || right-left > reach || bottom-top > reach {
        return Err(Miss::Definite("invalid scanned close button size"));
    }
    for (x, y) in [(left, top), (right-1, top), (left, bottom-1), (right-1, bottom-1), (left+(right-left)/2, top+(bottom-top)/2)] {
        if !is_close(x, y)? { return Err(Miss::Definite("scanned close button is not rectangular")); }
    }
    Ok(RECT { left, top, right, bottom })
}

/// The farthest coordinate from `inside` (on the button) towards `limit` (inclusive) where `is_on_button` still
/// holds, taking the button to be one unbroken run; None if a hit test fails.
fn extend_hit(inside: i32, limit: i32, mut is_on_button: impl FnMut(i32) -> Option<bool>) -> Option<i32> {
    let step = if limit >= inside { 1 } else { -1 };
    let (mut on, mut off) = (inside, limit + step);
    while (off - on).abs() > 1 {
        let middle = on + (off - on) / 2;
        if is_on_button(middle)? { on = middle } else { off = middle }
    }
    Some(on)
}

#[cfg(test)]
mod tests {
    use super::{extend_hit, hosted_console_processes, process_snapshot, scan_close_button, scanned_close_rect, WindowSummary};
    use crate::close_button::Miss;
    use windows::Win32::Foundation::RECT;

    #[test]
    fn extend_hit_finds_the_edges_of_the_button_within_the_limit() {
        // The button takes clicks on 100..=145; the provider reported 110..=139.
        let on = |x: i32| Some((100..=145).contains(&x));
        assert_eq!(extend_hit(110, 80, on), Some(100));
        assert_eq!(extend_hit(139, 170, on), Some(145));
        // Never past the limit, and not moved when the reported edge is the real one.
        assert_eq!(extend_hit(110, 105, on), Some(105));
        assert_eq!(extend_hit(145, 170, on), Some(145));
        assert_eq!(extend_hit(100, 100, on), Some(100));
        // A failed hit test gives up.
        assert_eq!(extend_hit(110, 80, |_| None), None);
    }

    fn scan_summary() -> WindowSummary {
        WindowSummary {
            hwnd: 0, process_id: 0, thread_id: 0, class: String::new(), title: String::new(),
            frame: RECT { left: -800, top: 100, right: 0, bottom: 600 }, dpi: 144,
            owner: 0, root_owner: 0, style: 0, ex_style: 0,
            is_visible: true, is_cloaked: false, is_minimized: false,
        }
    }

    #[test]
    fn caption_scan_finds_a_verified_rectangle_and_distinguishes_timeout_from_absence() {
        let before = scan_summary();
        let button = RECT { left: -70, top: 101, right: 0, bottom: 145 };
        let is_close = |x, y| Ok(x >= button.left && x < button.right && y >= button.top && y < button.bottom);
        assert_eq!(scan_close_button(&before, &is_close), Ok(button));
        assert_eq!(scan_close_button(&before, &|_, _| Ok(false)), Err(Miss::Definite("no close hit in caption scan")));
        assert_eq!(scan_close_button(&before, &|_, _| Err(Miss::Transient("timeout"))), Err(Miss::Transient("timeout")));
        // Do not let a failed edge query become a permanent negative cache entry.
        assert_eq!(scanned_close_rect(before.frame, before.scale(), -20, 110, &|_, _| Err(Miss::Transient("timeout"))),
            Err(Miss::Transient("timeout")));
    }

    #[test]
    fn caption_scan_rejects_non_rectangular_and_oversized_close_regions() {
        let before = scan_summary();
        let cross = |x: i32, y: i32| Ok((-70..0).contains(&x) && (100..145).contains(&y)
            && ((-40..-20).contains(&x) || (110..130).contains(&y)));
        assert_eq!(scanned_close_rect(before.frame, 1.5, -30, 120, &cross),
            Err(Miss::Definite("scanned close button is not rectangular")));
        assert_eq!(scanned_close_rect(before.frame, 1.5, -20, 110, &|_, _| Ok(true)),
            Err(Miss::Definite("invalid scanned close button size")));
    }

    #[test]
    fn process_snapshot_includes_current_process_and_hosted_console_ignores_empty_or_null() {
        let self_pid = std::process::id();
        let nodes = process_snapshot();
        let current = nodes.iter().find(|node| node.pid == self_pid).expect("current pid missing from snapshot");
        assert!(current.started.is_some(), "current process creation time missing");
        assert!(hosted_console_processes(&[]).is_empty());
        assert!(hosted_console_processes(&[0]).is_empty());
    }
}
