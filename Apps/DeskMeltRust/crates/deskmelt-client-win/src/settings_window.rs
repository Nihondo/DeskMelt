//! The settings window (the Mac client's Settings), drawn on a single Direct2D + DirectWrite canvas
//! (like `main_window.rs`): a list of pages on the left and, on the right, the selected page's
//! controls, graphical previews, sliders and drop-down menus.
//!
//! Rendering everything in one GPU-composited frame eliminates child-HWND scroll lag and gives
//! consistent dark, light and high-contrast theming without undocumented common-control themes.
//! Drop-down lists open native popup menus themed with `menu_theme::MenuTheme` so keyboard
//! navigation, scrolling and screen-reader (MSAA) behaviour remain native.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use dm_client_core::key_remap::{self, KeyChord, KeyRemapRule};
use dm_client_core::keyboard_identification::{
    KeyboardIdentification, KeyboardIdentificationResult, Outcome as IdentifyOutcome, Step as IdentifyStep,
};
use dm_client_core::keys::{self, CapturedKey, KeyCapture, KeyboardLayout};
use dm_client_core::mcp_setup;
use dm_client_core::overlay::Language;
use dm_client_core::settings::ClientSettings;
use dm_client_core::settings_form::{self, Control, Field, PAGES, Page, Text};
use dm_client_core::settings_scroll;
use dm_win::locale::date_and_time;
use dm_win::updater;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1CreateFactory, ID2D1Bitmap,
    ID2D1Factory1, ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, PAINTSTRUCT, ScreenToClient, UpdateWindow,
};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_CONTROL, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, FindWindowW,
    GetClientRect, GetCursorPos, GetWindowRect, HTBORDER, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT,
    HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, IDC_HAND, KillTimer, LoadCursorW, MF_CHECKED, MF_STRING, MINMAXINFO,
    MSG, PostMessageW, RegisterClassW, SW_SHOW, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TPM_TOPALIGN, TrackPopupMenu, WINDOW_EX_STYLE, WM_APP, WM_CAPTURECHANGED, WM_CLOSE,
    WM_DESTROY, WM_DPICHANGED, WM_DRAWITEM, WM_DWMCOMPOSITIONCHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MEASUREITEM, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST,
    WM_PAINT, WM_SETCURSOR, WM_SETFOCUS, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOLORCHANGE, WM_THEMECHANGED, WM_TIMER,
    WNDCLASSW, WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::add_server::center_over_main;
use crate::app::SavedServerRow;
use crate::menu_theme::MenuTheme;
use crate::settings_d2d::{
    self, Canvas, Formats, IdentifyFigure, Rect, RULE_CAPS_HEIGHT, RULE_CAPS_LINE_GAP,
    SystemColors, WHITE, appearance_palette, bitmap_from_hicon, color, measure_wrapped_height,
    with_alpha,
};

#[path = "settings_gamepad.rs"]
mod gamepad_page;

// Posted messages.
const WM_REBUILD_SERVERS: u32 = WM_APP + 1;
const WM_MCP_DONE: u32 = WM_APP + 2;
const WM_REBUILD_KEY_MAP: u32 = WM_APP + 5;
const WM_REFRESH_APPEARANCE: u32 = WM_APP + 6;
const WM_SYSTEM_PROBE: u32 = WM_APP + 7;

const CAPTURE_TIMER: usize = 2;
const SYSINFO_COPIED_TIMER: usize = 3;
/// Reads the connected game controllers again while their page is shown (XInput tells no one when one comes or goes).
const PAD_TIMER: usize = 4;
const PAD_TIMER_MS: u32 = 1_000;
const CAPTURE_TIMEOUT_MS: u32 = 60_000;

// Layout constants in DIPs.
const SIDEBAR: f32 = 196.0;
const MARGIN: f32 = 16.0;
const CONTENT_WIDTH: f32 = 470.0;
const SECTION_PAD_X: f32 = 14.0;
const SECTION_INNER_WIDTH: f32 = CONTENT_WIDTH - SECTION_PAD_X * 2.0;
const SECTION_ROW_PAD_Y: f32 = 10.0;
const SECTION_GAP: f32 = 14.0;
const SCROLLBAR_GUTTER: f32 = 14.0;
const CLIENT_WIDTH: f32 = SIDEBAR + MARGIN + CONTENT_WIDTH + MARGIN + SCROLLBAR_GUTTER;
const LABEL_WIDTH: f32 = 200.0;
const CONTROL_HEIGHT: f32 = 28.0;
const MIN_CLIENT_HEIGHT: f32 = 240.0;
const PAGE_ROW_HEIGHT: f32 = 36.0;
/// The top of the first sidebar row.
const SIDEBAR_TOP: f32 = 12.0;
const SERVER_ROW_HEIGHT: f32 = 56.0;
const SERVER_ICON_SIZE: f32 = 28.0;
const FORGET_WIDTH: f32 = 104.0;
const UPDATE_ROW_HEIGHT: f32 = 48.0;
const ABOUT_TOP_MARGIN: f32 = 48.0;
const ABOUT_ICON_SIZE: f32 = 64.0;
const IDENT_FIGURE_WIDTH: f32 = 300.0;
const SLIDER_THUMB_RADIUS: f32 = 8.0;
const WHEEL_STEP: f32 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExtraPage {
    KeyMap,
    Identify,
    /// A game controller profile (Settings › Game Controller › Edit…).
    PadProfile(uuid::Uuid),
    /// The key picker of one of that profile's controls.
    PadKey(uuid::Uuid, dm_client_core::gamepad_keys::PadControl),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    SelectPage(usize),
    Toggle(Field),
    ChoiceMenu(Field),
    CardOption(Field, usize),
    Slider(Field),
    Button(Field),
    ForgetServer(usize),
    McpCopyCommand,
    McpCopyJson,
    McpCopyPath,
    McpOpen,
    McpReveal,
    McpCheck,
    McpCopyResult,
    KeyMapBack,
    KeyMapPlatform(dm_protocol::ServerPlatform),
    KeyMapRemove(usize),
    KeyMapAdd,
    KeyMapCancel,
    KeyMapModifier(usize),
    KeyMapTargetMenu,
    KeyMapUseTarget,
    IdentifyAgain,
    IdentifyDone,
    IdentifySkip,
    IdentifyForget,
    CopySystemInfo,
    CheckForUpdates,
    ToggleAutomaticUpdateChecks,
    PadEditProfile(uuid::Uuid),
    PadNewProfile,
    PadBack,
    PadRename,
    PadDuplicate,
    PadDelete,
    PadChooseControl(dm_client_core::gamepad_keys::PadControl),
    PadClearControl(dm_client_core::gamepad_keys::PadControl),
    PadPickerCancel,
    PadKindMenu,
    PadPickerModifier(usize),
    PadPickerChoice,
    PadEnterText,
    PadPickerTitle,
    PadPickerUse,
}

impl Action {
    fn is_sidebar(&self) -> bool {
        matches!(self, Action::SelectPage(_))
    }
}

struct SliderDrag {
    field: Field,
    track: Rect,
    min: i32,
    max: i32,
    step: i32,
}

struct IdentifyState {
    identification: KeyboardIdentification,
    is_wrong: bool,
    is_automatic: bool,
    is_waiting: bool,
}

impl IdentifyState {
    fn new() -> Self {
        Self { identification: KeyboardIdentification::new(), is_wrong: false, is_automatic: false, is_waiting: false }
    }

    fn found(&self) -> Option<KeyboardIdentificationResult> {
        match self.identification.step() {
            IdentifyStep::Finished(keyboard_type) => KeyboardIdentificationResult::from_keyboard_type(keyboard_type),
            _ => None,
        }
    }
}

struct Adding {
    from: Option<u16>,
    switched_on: u64,
    message: Option<Text>,
}

struct KeyMapState {
    platform: dm_protocol::ServerPlatform,
    adding: Option<Adding>,
    target_index: usize,
}

enum McpOutcome {
    Open(PathBuf),
    Reveal(PathBuf),
    Text(String, bool),
}

struct State {
    hwnd: HWND,
    scale: f32,
    dark: bool,
    contrast: Option<SystemColors>,
    appearance_pending: bool,
    factory: ID2D1Factory1,
    write: IDWriteFactory,
    wic: IWICImagingFactory,
    target: Option<ID2D1HwndRenderTarget>,
    formats: Formats,
    about_bitmap: Option<ID2D1Bitmap>,
    page_list: Vec<Page>,
    page: usize,
    settings: ClientSettings,
    servers: Vec<SavedServerRow>,
    scroll: f32,
    content_height: f32,
    min_size: (i32, i32),
    hits: Vec<(Rect, Action)>,
    focus_items: Vec<(Rect, Action)>,
    slider_tracks: Vec<(Field, Rect, i32, i32, i32)>,
    hover: Option<usize>,
    pointer: Option<(f32, f32)>,
    is_tracking_pointer: bool,
    focus: Option<Action>,
    shows_keyboard_focus: bool,
    has_keyboard_focus: bool,
    open_combo: Option<Action>,
    dragging_slider: Option<SliderDrag>,
    dragging_scrollbar: Option<(f32, f32)>,
    scrollbar_track: Option<Rect>,
    scrollbar_thumb: Option<Rect>,
    mcp_result: String,
    mcp_is_error: bool,
    mcp_is_busy: bool,
    os_text: String,
    tailscale_status: Option<dm_win::tailscale::ProbeStatus>,
    tailscale_probing: bool,
    sysinfo_copied: bool,
    /// What the Updates page showed last (`PAD_TIMER`): WinSparkle checks on its own threads.
    last_update_check: Option<u64>,
}

static TAILSCALE_PROBE_RESULT: Mutex<Option<dm_win::tailscale::ProbeStatus>> = Mutex::new(None);

fn spawn_tailscale_probe(hwnd: HWND) {
    let should_start = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(state) = slot.as_mut() else { return false };
        if state.tailscale_probing {
            return false;
        }
        state.tailscale_probing = true;
        true
    });
    if !should_start {
        return;
    }
    let raw_hwnd = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("settings-tailscale-probe".into()).spawn(move || {
        let status = dm_win::tailscale::probe_status();
        *TAILSCALE_PROBE_RESULT.lock().unwrap() = Some(status);
        unsafe {
            let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_SYSTEM_PROBE, WPARAM(0), LPARAM(0));
        }
    });
}

thread_local! {
    static WINDOW: RefCell<Option<State>> = const { RefCell::new(None) };
    static KEY_MAP: RefCell<KeyMapState> = const {
        RefCell::new(KeyMapState { platform: dm_protocol::ServerPlatform::MacOs, adding: None, target_index: 0 })
    };
    static EXTRA: Cell<ExtraPage> = const { Cell::new(ExtraPage::KeyMap) };
    static IDENTIFY: RefCell<IdentifyState> = RefCell::new(IdentifyState::new());
    /// The controllers the Game Controller page showed last (`PAD_TIMER`).
    static SHOWN_PADS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// The finished MCP jobs, each with the settings window (as `isize`) that started it: a window closed meanwhile
/// leaves its outcome here, and the next window must not show it.
static MCP_OUTCOMES: Mutex<Vec<(isize, McpOutcome)>> = Mutex::new(Vec::new());

fn visible_pages() -> Vec<Page> {
    let is_shown = |page: &Page| match page {
        Page::Mcp => mcp_helper().is_some(),
        Page::Updates => updater::is_available(),
        _ => true,
    };
    PAGES.iter().copied().filter(is_shown).collect()
}

fn pick(text: Text) -> &'static str {
    text.get(crate::add_server::language())
}

fn connected_keyboard_line(settings: &ClientSettings) -> String {
    let current = settings_form::identification_name(settings.pc_keyboard_identification());
    format!("{}: {}", pick(settings_form::IDENTIFY_CONNECTED_KEYBOARD), pick(current))
}

fn invalidate(window: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(window), None, false);
    }
}

fn window_style() -> windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE {
    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME
}

fn outer_size_for(client_w_dip: f32, client_h_dip: f32, scale: f32) -> (i32, i32) {
    let dpi = (96.0 * scale).round() as u32;
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: (client_w_dip * scale).round() as i32,
        bottom: (client_h_dip * scale).round() as i32,
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut frame, window_style(), false, WINDOW_EX_STYLE(0), dpi);
    }
    (frame.right - frame.left, frame.bottom - frame.top)
}

// MARK: Public API

pub fn show() {
    if let Some(window) = WINDOW.with(|slot| slot.borrow().as_ref().map(|state| state.hwnd)) {
        unsafe {
            let _ = ShowWindow(window, SW_SHOW);
            let _ = SetForegroundWindow(window);
        }
        return;
    }
    if let Err(error) = create() {
        dm_win::log!("cannot make the settings window: {error}");
    }
}

pub fn refresh(settings: &ClientSettings) {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.settings = settings.clone();
        Some(state.hwnd)
    });
    if let Some(hwnd) = hwnd {
        invalidate(hwnd);
    }
}

pub fn refresh_servers() {
    let hwnd = WINDOW.with(|slot| slot.borrow().as_ref().map(|state| state.hwnd));
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_REBUILD_SERVERS, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn ask_which_keyboard() {
    dm_win::log!("asking which keyboard this is (Identify Keyboard)");
    show();
    open_identify(true);
}

/// For the message loop: handles Tab, arrows, Space, Enter and slider keys while the settings window has focus.
pub fn handle_message(message: &MSG) -> bool {
    let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|state| state.hwnd)) else {
        return false;
    };
    if message.hwnd != hwnd || message.message != windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN {
        return false;
    }
    if unsafe { GetFocus() } != hwnd {
        return false;
    }
    let held = |vk: i32| unsafe { GetKeyState(vk) } < 0;
    if held(VK_CONTROL.0 as i32) || held(VK_MENU.0 as i32) {
        return false;
    }
    let key = message.wParam.0 as u16;
    let shift = held(VK_SHIFT.0 as i32);
    handle_key(hwnd, key, shift, message.lParam.0 & (1 << 30) != 0)
}

// MARK: Window creation, DPI & appearance

fn create() -> windows::core::Result<()> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: w!("DeskMeltSettings"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };

    let title = HSTRING::from(dm_client_core::localized::tr(crate::add_server::language(), "DeskMelt Settings"));
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("DeskMeltSettings"),
            PCWSTR(title.as_ptr()),
            window_style(),
            200,
            200,
            400,
            300,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    crate::app_icon::set_window_icons(hwnd);

    let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let language = crate::add_server::language();
    let formats = Formats::new(&write, language)?;

    let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    let contrast = dm_win::theme::high_contrast().then(SystemColors::current);
    let dark = crate::store::is_dark_theme() && contrast.is_none();
    let settings = crate::app::current_settings().unwrap_or_default();
    let servers = crate::app::saved_servers();
    let page_list = visible_pages();

    KEY_MAP.with(|state| {
        let mut s = state.borrow_mut();
        s.adding = None;
        s.target_index = 0;
    });

    // Measure tallest page height to fit the initial window height cleanly to the work area.
    let tallest_dip = measure_tallest_page(&write, &formats, &page_list, &settings, &servers);
    let work = target_work_area(hwnd);
    let (fixed_width, wanted_height) = outer_size_for(CLIENT_WIDTH, tallest_dip + MARGIN, scale);
    let outer_height = settings_scroll::fit_height(wanted_height, work.bottom - work.top);
    let min_size = (fixed_width, outer_size_for(CLIENT_WIDTH, min_client_height(page_list.len()), scale).1);

    dm_win::theme::set_dark_title_bar(hwnd, dark);

    WINDOW.with(|slot| {
        *slot.borrow_mut() = Some(State {
            hwnd,
            scale,
            dark,
            contrast,
            appearance_pending: false,
            factory,
            write,
            wic,
            target: None,
            formats,
            about_bitmap: None,
            page_list,
            page: 0,
            settings,
            servers,
            scroll: 0.0,
            content_height: 0.0,
            min_size,
            hits: Vec::new(),
            focus_items: Vec::new(),
            slider_tracks: Vec::new(),
            hover: None,
            pointer: None,
            is_tracking_pointer: false,
            focus: None,
            shows_keyboard_focus: false,
            has_keyboard_focus: false,
            open_combo: None,
            dragging_slider: None,
            dragging_scrollbar: None,
            scrollbar_track: None,
            scrollbar_thumb: None,
            mcp_result: String::new(),
            mcp_is_error: false,
            mcp_is_busy: false,
            os_text: dm_win::system_info::os_description(),
            tailscale_status: None,
            tailscale_probing: false,
            sysinfo_copied: false,
            last_update_check: updater::last_check(),
        });
    });
    spawn_tailscale_probe(hwnd);

    unsafe {
        SetTimer(Some(hwnd), PAD_TIMER, PAD_TIMER_MS, None);
        let _ = SetWindowPos(hwnd, None, 0, 0, fixed_width, outer_height, SWP_NOMOVE | SWP_NOZORDER);
    }
    center_over_main(hwnd);
    keep_in_work_area(hwnd, &work);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    Ok(())
}

fn queue_appearance(window: HWND) {
    let post = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(state) = slot.as_mut() else { return false };
        if state.appearance_pending {
            return false;
        }
        state.appearance_pending = true;
        true
    });
    if post && unsafe { PostMessageW(Some(window), WM_REFRESH_APPEARANCE, WPARAM(0), LPARAM(0)) }.is_err() {
        WINDOW.with(|slot| {
            if let Some(state) = slot.borrow_mut().as_mut() {
                state.appearance_pending = false;
            }
        });
    }
}

fn apply_appearance() {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.appearance_pending = false;
        let contrast = dm_win::theme::high_contrast().then(SystemColors::current);
        let dark = crate::store::is_dark_theme() && contrast.is_none();
        state.dark = dark;
        state.contrast = contrast;
        state.target = None;
        state.about_bitmap = None;
        Some((state.hwnd, dark))
    });
    if let Some((hwnd, dark)) = hwnd {
        dm_win::theme::set_dark_title_bar(hwnd, dark);
        invalidate(hwnd);
    }
}

/// The smallest client height, in DIPs: every sidebar row stays visible (the sidebar does not scroll).
fn min_client_height(page_count: usize) -> f32 {
    (SIDEBAR_TOP + page_count as f32 * (PAGE_ROW_HEIGHT + 2.0) + 10.0).max(MIN_CLIENT_HEIGHT)
}

fn apply_dpi(window: HWND, dpi: u32, suggested: Option<RECT>) {
    if dpi == 0 {
        return;
    }
    let scale = dpi as f32 / 96.0;
    let page_count = WINDOW.with(|slot| slot.borrow().as_ref().map_or(0, |s| s.page_list.len()));
    let (fixed_width, min_height) = outer_size_for(CLIENT_WIDTH, min_client_height(page_count), scale);
    let target = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.scale = scale;
        state.min_size = (fixed_width, min_height);
        state.about_bitmap = None;
        state.target.clone()
    });
    if let Some(target) = target {
        unsafe { target.SetDpi(dpi as f32, dpi as f32) };
    }
    if let Some(rect) = suggested {
        let height = (rect.bottom - rect.top).max(min_height);
        unsafe {
            let _ = SetWindowPos(window, None, rect.left, rect.top, fixed_width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    invalidate(window);
}

fn target_work_area(window: HWND) -> RECT {
    unsafe {
        let anchor = FindWindowW(w!("DeskMeltMain"), PCWSTR::null()).unwrap_or(window);
        let monitor = MonitorFromWindow(anchor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut info).as_bool() { info.rcWork } else { RECT::default() }
    }
}

fn keep_in_work_area(window: HWND, work: &RECT) {
    if work.right <= work.left || work.bottom <= work.top {
        return;
    }
    let mut frame = RECT::default();
    unsafe {
        if GetWindowRect(window, &mut frame).is_err() {
            return;
        }
        let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
        let x = frame.left.min(work.right - width).max(work.left);
        let y = frame.top.min(work.bottom - height).max(work.top);
        let _ = SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

// MARK: Initial page height measurement

fn measure_tallest_page(
    write: &IDWriteFactory,
    formats: &Formats,
    page_list: &[Page],
    settings: &ClientSettings,
    servers: &[SavedServerRow],
) -> f32 {
    let mut tallest = (page_list.len() as f32 * PAGE_ROW_HEIGHT + 2.0 * MARGIN).max(MIN_CLIENT_HEIGHT);
    for page in page_list {
        let h = measure_page_height(write, formats, *page, settings, servers);
        tallest = tallest.max(h);
    }
    tallest
}

struct FormSection {
    header: Option<Text>,
    items: Vec<settings_form::Item>,
    footer: Option<Text>,
}

/// Groups a page's `settings_form::Item`s into Mac-style `.formStyle(.grouped)` sections:
/// an `Item.header` starts a new section, and an `Item.note` becomes the section's footer.
fn group_sections(items: Vec<settings_form::Item>) -> Vec<FormSection> {
    let mut sections = Vec::new();
    let mut current = FormSection { header: None, items: Vec::new(), footer: None };
    for item in items {
        if item.header.is_some() && !current.items.is_empty() {
            sections.push(current);
            current = FormSection { header: item.header, items: Vec::new(), footer: None };
        } else if item.header.is_some() {
            current.header = item.header;
        }
        let note = item.note;
        current.items.push(item);
        if note.is_some() {
            current.footer = note;
            sections.push(current);
            current = FormSection { header: None, items: Vec::new(), footer: None };
        }
    }
    if !current.items.is_empty() {
        sections.push(current);
    }
    sections
}

fn measure_item_row_height(
    write: &IDWriteFactory,
    formats: &Formats,
    item: &settings_form::Item,
    settings: &ClientSettings,
) -> f32 {
    let field = item.field;
    let label = pick(item.label);
    let inner_h = match field.control() {
        Control::Toggle => CONTROL_HEIGHT,
        Control::Choice(choices)
            if settings_form::card_metrics(field.preview(), choices.len(), SECTION_INNER_WIDTH as i32).is_some() =>
        {
            let metrics = settings_form::card_metrics(field.preview(), choices.len(), SECTION_INNER_WIDTH as i32).expect("checked");
            let title_h = measure_wrapped_height(write, &formats.wrap, label, SECTION_INNER_WIDTH).max(20.0);
            title_h + 8.0 + metrics.height as f32
        }
        Control::Choice(_) => {
            let label_h = if matches!(field, Field::ShortcutScope(_)) {
                CONTROL_HEIGHT
            } else {
                measure_wrapped_height(write, &formats.wrap, label, LABEL_WIDTH).max(CONTROL_HEIGHT)
            };
            let mut h = CONTROL_HEIGHT.max(label_h);
            if field.preview() == Some(settings_form::Preview::ModifierKeys) {
                h += 8.0 + settings_d2d::preview_height(field).unwrap_or(0.0);
            }
            h
        }
        Control::Percent { .. } => {
            // FadedWindow preview (64x40) sits inline beside the slider like Mac.
            let label_h = measure_wrapped_height(write, &formats.wrap, label, 168.0).max(CONTROL_HEIGHT);
            let row_min = if field.preview() == Some(settings_form::Preview::FadedWindow) { 40.0 } else { CONTROL_HEIGHT };
            row_min.max(label_h)
        }
        Control::Button(_) => {
            let text = if field == Field::IdentifyKeyboard { connected_keyboard_line(settings) } else { label.to_string() };
            let label_h = measure_wrapped_height(write, &formats.wrap, &text, SECTION_INNER_WIDTH - 130.0).max(CONTROL_HEIGHT);
            CONTROL_HEIGHT.max(label_h)
        }
    };
    inner_h + SECTION_ROW_PAD_Y * 2.0
}

fn measure_page_height(
    write: &IDWriteFactory,
    formats: &Formats,
    page: Page,
    settings: &ClientSettings,
    servers: &[SavedServerRow],
) -> f32 {
    let mut y = MARGIN;
    for section in group_sections(settings_form::items(page)) {
        if section.header.is_some() {
            y += 24.0;
        }
        let mut card_h = 0.0;
        let mut has_legend = false;
        for item in &section.items {
            if matches!(item.field, Field::ShortcutScope(_)) && !has_legend {
                has_legend = true;
                card_h += settings_d2d::legend_height(SECTION_INNER_WIDTH, 3) + SECTION_ROW_PAD_Y * 2.0;
            }
            card_h += measure_item_row_height(write, formats, item, settings);
        }
        y += card_h;
        if let Some(footer) = section.footer {
            let fh = measure_wrapped_height(write, &formats.note, pick(footer), CONTENT_WIDTH - 8.0);
            y += 6.0 + fh;
        }
        y += SECTION_GAP;
    }
    match page {
        Page::Servers => {
            let card_h = if servers.is_empty() { 48.0 } else { servers.len() as f32 * SERVER_ROW_HEIGHT };
            let fh = measure_wrapped_height(write, &formats.note, pick(settings_form::SERVERS_NOTE), CONTENT_WIDTH - 8.0);
            y += card_h + 6.0 + fh + SECTION_GAP;
        }
        Page::Mcp => {
            let tagline_h = measure_wrapped_height(write, &formats.note, pick(mcp_setup::TAGLINE), CONTENT_WIDTH - 8.0);
            y += 108.0 + 6.0 + tagline_h + SECTION_GAP + 92.0 + SECTION_GAP + 138.0 + SECTION_GAP;
        }
        Page::GameController => y += gamepad_page::page_height(write, formats),
        Page::Updates => {
            let note_h = measure_wrapped_height(write, &formats.note, pick(settings_form::UPDATES_NOTE), CONTENT_WIDTH - 8.0);
            y += UPDATE_ROW_HEIGHT * 3.0 + SECTION_GAP + UPDATE_ROW_HEIGHT + 6.0 + note_h + SECTION_GAP;
        }
        Page::About => {
            let tagline_h = measure_wrapped_height(write, &formats.about_sub, pick(settings_form::ABOUT_TAGLINE), CONTENT_WIDTH);
            // Reserve space for the System Information section (5 rows: OS, GPU, HEVC, H.264, Tailscale).
            y += ABOUT_TOP_MARGIN + ABOUT_ICON_SIZE + 12.0 + 30.0 + 26.0 + tagline_h + 22.0 + 30.0 + 5.0 * 44.0 + SECTION_GAP;
        }
        _ => {}
    }
    y
}

// MARK: Painting (single GPU-composited Direct2D pass)

struct PaintCtx<'a> {
    c: Canvas<'a>,
    hits: &'a mut Vec<(Rect, Action)>,
    focus_items: &'a mut Vec<(Rect, Action)>,
    slider_tracks: &'a mut Vec<(Field, Rect, i32, i32, i32)>,
    pointer: Option<(f32, f32)>,
    focus: Option<&'a Action>,
    shows_focus: bool,
    open_combo: Option<&'a Action>,
    viewport: Rect,
}

impl PaintCtx<'_> {
    fn is_focused(&self, action: &Action) -> bool {
        self.shows_focus && self.focus == Some(action)
    }

    fn register(&mut self, rect: Rect, action: Action) -> bool {
        self.focus_items.push((rect, action.clone()));
        if let Some(vis) = rect.intersect(self.viewport) {
            self.hits.push((vis, action));
            self.pointer.is_some_and(|(px, py)| vis.contains(px, py))
        } else {
            false
        }
    }

    fn focus_ring(&self, rect: Rect, radius: f32) {
        self.c.outline_rounded(rect.inset(-1.5), radius + 1.5, self.c.palette.brand, 2.0);
    }

    fn draw_button(&mut self, rect: Rect, label: &str, action: Action, enabled: bool, primary: bool) {
        self.draw_button_styled(rect, label, action, enabled, primary, false);
    }

    fn draw_button_destructive(&mut self, rect: Rect, label: &str, action: Action, enabled: bool) {
        self.draw_button_styled(rect, label, action, enabled, false, true);
    }

    fn draw_button_styled(&mut self, rect: Rect, label: &str, action: Action, enabled: bool, primary: bool, destructive: bool) {
        let hovered = if enabled { self.register(rect, action.clone()) } else { false };
        let focused = enabled && self.is_focused(&action);
        let radius = 6.0;
        if primary {
            let fill = if !enabled {
                with_alpha(self.c.palette.brand, 0.45)
            } else {
                self.c.palette.brand
            };
            self.c.fill_rounded(rect, radius, fill);
            if hovered {
                self.c.fill_rounded(rect, radius, with_alpha(WHITE, 0.14));
            }
            if focused {
                self.focus_ring(rect, radius);
            }
            let fg = if enabled { self.c.palette.button_text } else { with_alpha(self.c.palette.button_text, 0.65) };
            self.c.text(label, rect, &self.c.formats.button_bold, fg);
        } else {
            let fill = if hovered { self.c.palette.field_hover } else { self.c.palette.field };
            self.c.fill_rounded(rect, radius, fill);
            let border = if focused { self.c.palette.brand } else { self.c.palette.border };
            self.c.outline_rounded(rect, radius, border, if focused { 1.8 } else { 1.0 });
            let fg = if !enabled {
                self.c.palette.disabled
            } else if destructive && !self.c.high_contrast {
                self.c.palette.danger
            } else {
                self.c.palette.text
            };
            self.c.text(label, rect, &self.c.formats.button, fg);
        }
    }

    fn draw_checkbox(&mut self, rect: Rect, label: &str, checked: bool, enabled: bool, action: Action) {
        let hovered = if enabled { self.register(rect, action.clone()) } else { false };
        let focused = enabled && self.is_focused(&action);
        let box_size = 18.0;
        let box_rect = Rect::new(rect.x, rect.y + (rect.h - box_size) / 2.0, box_size, box_size);
        let radius = 4.0;
        if checked {
            let fill = if enabled { self.c.palette.brand } else { with_alpha(self.c.palette.brand, 0.45) };
            self.c.fill_rounded(box_rect, radius, fill);
            if hovered {
                self.c.fill_rounded(box_rect, radius, with_alpha(WHITE, 0.12));
            }
            self.c.checkmark(box_rect, self.c.palette.button_text);
        } else {
            let fill = if hovered { self.c.palette.field_hover } else { self.c.palette.field };
            self.c.fill_rounded(box_rect, radius, fill);
            let border = if focused { self.c.palette.brand } else if enabled { self.c.palette.border } else { with_alpha(self.c.palette.border, 0.5) };
            self.c.outline_rounded(box_rect, radius, border, if focused { 1.8 } else { 1.2 });
        }
        if focused {
            self.focus_ring(box_rect, radius);
        }
        let text_rect = Rect::new(rect.x + box_size + 8.0, rect.y, (rect.w - box_size - 8.0).max(0.0), rect.h);
        let fg = if enabled { self.c.palette.text } else { self.c.palette.disabled };
        self.c.text(label, text_rect, &self.c.formats.body_vcenter, fg);
    }

    fn draw_dropdown(&mut self, rect: Rect, text: &str, enabled: bool, action: Action) {
        let hovered = if enabled { self.register(rect, action.clone()) } else { false };
        let is_open = self.open_combo == Some(&action);
        let focused = enabled && (self.is_focused(&action) || is_open);
        let radius = 6.0;
        let fill = if hovered || is_open { self.c.palette.field_hover } else { self.c.palette.field };
        self.c.fill_rounded(rect, radius, fill);
        let border = if focused { self.c.palette.brand } else { self.c.palette.border };
        self.c.outline_rounded(rect, radius, border, if focused { 1.8 } else { 1.0 });

        let chevron_w = 26.0;
        let text_rect = Rect::new(rect.x + 10.0, rect.y, (rect.w - 10.0 - chevron_w).max(0.0), rect.h);
        let fg = if enabled { self.c.palette.text } else { self.c.palette.disabled };
        self.c.text(text, text_rect, &self.c.formats.body_vcenter, fg);

        let chevron_color = if enabled { self.c.palette.secondary } else { self.c.palette.disabled };
        self.c.chevron(rect.x + rect.w - chevron_w / 2.0, rect.y + rect.h / 2.0, 4.0, chevron_color);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_slider(&mut self, rect: Rect, field: Field, value: i32, min: i32, max: i32, step: i32, enabled: bool) {
        let action = Action::Slider(field);
        let hovered = if enabled { self.register(rect, action.clone()) } else { false };
        if enabled {
            self.slider_tracks.push((field, rect, min, max, step));
        }
        let focused = enabled && self.is_focused(&action);
        let r = SLIDER_THUMB_RADIUS;
        if rect.w <= r * 2.0 {
            return;
        }
        let cy = rect.y + rect.h / 2.0;
        let span = (max - min).max(1) as f32;
        let frac = ((value - min) as f32 / span).clamp(0.0, 1.0);
        let thumb_x = rect.x + r + (rect.w - r * 2.0) * frac;

        let track_bg = if self.c.high_contrast { self.c.palette.disabled } else { with_alpha(self.c.palette.secondary, 0.30) };
        self.c.fill_rounded(Rect::new(rect.x, cy - 2.0, rect.w, 4.0), 2.0, track_bg);
        let fill_color = if enabled { self.c.palette.brand } else { with_alpha(self.c.palette.brand, 0.45) };
        self.c.fill_rounded(Rect::new(rect.x, cy - 2.0, (thumb_x - rect.x).max(0.0), 4.0), 2.0, fill_color);

        if focused {
            self.c.dot(thumb_x, cy, r + 3.0, with_alpha(self.c.palette.brand, 0.35));
        }
        if self.c.high_contrast {
            self.c.dot(thumb_x, cy, r, self.c.palette.text);
        } else {
            self.c.dot(thumb_x, cy + 1.0, r, color(0.0, 0.0, 0.0, 0.25));
            let thumb_r = if hovered { r + 0.8 } else { r };
            self.c.dot(thumb_x, cy, thumb_r, WHITE);
            self.c.outline_ellipse(Rect::new(thumb_x - thumb_r, cy - thumb_r, thumb_r * 2.0, thumb_r * 2.0), color(0.0, 0.0, 0.0, 0.14), 0.8, false);
        }
    }

    fn draw_icon_button(&mut self, rect: Rect, glyph: &str, col: dm_win::d2d::D2D1_COLOR_F, action: Action) {
        let hovered = self.register(rect, action.clone());
        let focused = self.is_focused(&action);
        if hovered {
            self.c.fill_rounded(rect, 6.0, self.c.palette.hover);
        }
        self.c.text(glyph, rect, &self.c.formats.icon, col);
        if focused {
            self.focus_ring(rect, 6.0);
        }
    }
}

#[derive(Clone, Copy)]
enum InfoTone {
    Neutral,
    Success,
    Warning,
    Danger,
}

fn client_system_info_rows(os_text: &str, tailscale: Option<&dm_win::tailscale::ProbeStatus>) -> Vec<(String, String, InfoTone)> {
    use crate::viewer::DecodeSupport;
    let language = crate::add_server::language();
    let tr = |key: &'static str| dm_client_core::localized::tr(language, key).to_string();
    let caps = crate::app::decode_capabilities();
    let mut rows = Vec::new();
    rows.push((tr("OS"), os_text.to_string(), InfoTone::Neutral));
    if let Some(gpu) = caps.as_ref().and_then(|c| c.gpu_name.as_ref()) {
        rows.push((tr("GPU"), gpu.clone(), InfoTone::Neutral));
    }
    let decode_row = |label_key: &'static str, support: Option<DecodeSupport>| {
        let label = tr(label_key);
        match support {
            Some(DecodeSupport::Hardware) => (label, tr("Hardware"), InfoTone::Success),
            Some(DecodeSupport::Software) => (label, tr("Software"), InfoTone::Warning),
            Some(DecodeSupport::Unavailable) | None => (label, tr("Unavailable"), InfoTone::Danger),
        }
    };
    rows.push(decode_row("HEVC Decode", caps.as_ref().map(|c| c.hevc)));
    rows.push(decode_row("H.264 Decode", caps.as_ref().map(|c| c.h264)));
    let (ts_val, ts_tone) = match tailscale {
        None => (tr("Checking…"), InfoTone::Neutral),
        Some(dm_win::tailscale::ProbeStatus::Connected(addr)) => (
            dm_client_core::localized::text(language, "Connected ({address})", &[("address", addr.clone())]),
            InfoTone::Success,
        ),
        Some(dm_win::tailscale::ProbeStatus::NotLoggedIn) => (tr("Not Logged In"), InfoTone::Warning),
        Some(dm_win::tailscale::ProbeStatus::NotRunning) => (tr("Not Running"), InfoTone::Warning),
        Some(dm_win::tailscale::ProbeStatus::NotInstalled) => (tr("Not Installed"), InfoTone::Warning),
    };
    rows.push((tr("Tailscale"), ts_val, ts_tone));
    rows
}

fn ensure_target(state: &mut State, pixel_w: u32, pixel_h: u32) -> Option<ID2D1HwndRenderTarget> {
    if state.target.is_none() {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0 * state.scale,
            dpiY: 96.0 * state.scale,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: state.hwnd,
            pixelSize: D2D_SIZE_U { width: pixel_w, height: pixel_h },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        match unsafe { state.factory.CreateHwndRenderTarget(&props, &hwnd_props) } {
            Ok(target) => {
                state.target = Some(target);
                state.about_bitmap = None;
            }
            Err(error) => {
                dm_win::log!("cannot make settings render target: {error}");
                return None;
            }
        }
    }
    state.target.clone()
}

fn ensure_about_bitmap(state: &mut State, target: &ID2D1HwndRenderTarget) -> Option<ID2D1Bitmap> {
    if state.about_bitmap.is_none() {
        let pixels = (ABOUT_ICON_SIZE * state.scale).round() as i32;
        if let Some(icon) = crate::app_icon::icon_of_size(pixels) {
            state.about_bitmap = bitmap_from_hicon(&state.wic, target, icon);
        }
    }
    state.about_bitmap.clone()
}

fn paint(state: &mut State) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(state.hwnd, &mut client);
    }
    let (pixel_w, pixel_h) = (client.right.max(1) as u32, client.bottom.max(1) as u32);
    let Some(target) = ensure_target(state, pixel_w, pixel_h) else { return };
    let (width, height) = (pixel_w as f32 / state.scale, pixel_h as f32 / state.scale);
    let palette = appearance_palette(state.dark, state.contrast);
    let about_bitmap = if state.page_list.get(state.page) == Some(&Page::About) {
        ensure_about_bitmap(state, &target)
    } else {
        None
    };

    state.hits.clear();
    state.focus_items.clear();
    state.slider_tracks.clear();
    state.scrollbar_track = None;
    state.scrollbar_thumb = None;

    let page_list = state.page_list.clone();
    let active_page = state.page;
    let settings = state.settings.clone();
    let servers = state.servers.clone();
    let scroll = state.scroll;
    let pointer = state.pointer;
    let focus = state.focus.clone();
    let shows_focus = state.has_keyboard_focus && state.shows_keyboard_focus;
    let open_combo = state.open_combo.clone();
    let mcp_result = state.mcp_result.clone();
    let mcp_is_error = state.mcp_is_error;
    let mcp_is_busy = state.mcp_is_busy;
    let is_dragging_scrollbar = state.dragging_scrollbar.is_some();
    let sysinfo_copied = state.sysinfo_copied;
    let system_rows = if page_list.get(active_page) == Some(&Page::About) {
        client_system_info_rows(&state.os_text, state.tailscale_status.as_ref())
    } else {
        Vec::new()
    };

    unsafe {
        target.BeginDraw();
        target.Clear(Some(&palette.background));
    }

    let content_height;
    {
        let canvas = Canvas::new(&target, &state.factory, &state.write, &state.formats, palette, state.dark, state.contrast.is_some());
        let mut ctx = PaintCtx {
            c: canvas,
            hits: &mut state.hits,
            focus_items: &mut state.focus_items,
            slider_tracks: &mut state.slider_tracks,
            pointer,
            focus: focus.as_ref(),
            shows_focus,
            open_combo: open_combo.as_ref(),
            viewport: Rect::new(0.0, 0.0, SIDEBAR, height),
        };

        // 1. Sidebar
        paint_sidebar(&mut ctx, &page_list, active_page, height);

        // 2. Scrollable right content pane
        let pane_viewport = Rect::new(SIDEBAR, 0.0, (width - SIDEBAR).max(0.0), height);
        ctx.viewport = pane_viewport;
        ctx.c.push_clip(pane_viewport);

        let left = SIDEBAR + MARGIN;
        let top = MARGIN - scroll;
        let bottom = if let Some(&page) = page_list.get(active_page) {
            paint_standard_page(&mut ctx, page, left, top, &settings, &servers, about_bitmap.as_ref(), &system_rows, sysinfo_copied, &mcp_result, mcp_is_error, mcp_is_busy)
        } else {
            paint_extra_page(&mut ctx, left, top, &settings)
        };
        content_height = (bottom - top) + MARGIN * 2.0;

        ctx.c.pop_clip();

        // 3. Slim custom Direct2D scrollbar (drawn over the right gutter when content overflows)
        if content_height > height + 0.5 {
            let track = Rect::new(width - 11.0, 6.0, 8.0, (height - 12.0).max(0.0));
            let max_scroll = (content_height - height).max(1.0);
            let thumb_h = ((height / content_height) * track.h).clamp(28.0, track.h);
            let thumb_y = track.y + (scroll / max_scroll).clamp(0.0, 1.0) * (track.h - thumb_h);
            let thumb = Rect::new(track.x + 1.0, thumb_y, 6.0, thumb_h);
            let hovered = is_dragging_scrollbar || pointer.is_some_and(|(px, py)| track.contains(px, py));
            let thumb_draw = if hovered { Rect::new(track.x, thumb_y, 8.0, thumb_h) } else { thumb };
            let col = if hovered { palette.scrollbar_hover } else { palette.scrollbar };
            ctx.c.fill_rounded(thumb_draw, thumb_draw.w / 2.0, col);
            state.scrollbar_track = Some(track);
            state.scrollbar_thumb = Some(thumb);
        }
    }

    state.content_height = content_height;
    let clamped = state.scroll.clamp(0.0, (content_height - height).max(0.0));
    if (clamped - state.scroll).abs() > 0.5 {
        state.scroll = clamped;
        invalidate(state.hwnd);
    }

    if let Err(error) = unsafe { target.EndDraw(None, None) } {
        dm_win::log!("settings window EndDraw failed ({error}); recreating render target");
        state.target = None;
        state.about_bitmap = None;
        invalidate(state.hwnd);
    }
}

fn paint_sidebar(ctx: &mut PaintCtx, page_list: &[Page], active_page: usize, height: f32) {
    ctx.c.fill_rect(Rect::new(0.0, 0.0, SIDEBAR, height), ctx.c.palette.sidebar);
    ctx.c.line((SIDEBAR - 0.5, 0.0), (SIDEBAR - 0.5, height), ctx.c.palette.divider, 1.0);

    // When showing Key Mapping or Identify Keyboard (extra page), keep Keyboard highlighted in the sidebar; a game
    // controller profile or key keeps Game Controller.
    let highlighted = if active_page < page_list.len() {
        Some(active_page)
    } else {
        let owner = match EXTRA.with(Cell::get) {
            ExtraPage::PadProfile(_) | ExtraPage::PadKey(..) => Page::GameController,
            ExtraPage::KeyMap | ExtraPage::Identify => Page::Keyboard,
        };
        page_list.iter().position(|p| *p == owner)
    };

    let mut y = SIDEBAR_TOP;
    for (index, page) in page_list.iter().enumerate() {
        let row = Rect::new(10.0, y, SIDEBAR - 20.0, PAGE_ROW_HEIGHT);
        let action = Action::SelectPage(index);
        let hovered = ctx.register(row, action.clone());
        let selected = highlighted == Some(index);
        let focused = ctx.is_focused(&action);

        if selected {
            ctx.c.fill_rounded(row, 8.0, ctx.c.palette.selection);
        } else if hovered {
            ctx.c.fill_rounded(row, 8.0, ctx.c.palette.hover);
        }
        if focused {
            ctx.focus_ring(row, 8.0);
        }

        let fg = if selected { ctx.c.palette.selection_text } else { ctx.c.palette.text };
        let glyph = page.glyph().to_string();
        ctx.c.text(&glyph, Rect::new(row.x + 8.0, row.y, 24.0, row.h), &ctx.c.formats.icon, fg);
        ctx.c.text(pick(page.title()), Rect::new(row.x + 36.0, row.y, row.w - 42.0, row.h), &ctx.c.formats.body_vcenter, fg);
        y += PAGE_ROW_HEIGHT + 2.0;
    }
}

fn paint_section_card(ctx: &PaintCtx, rect: Rect) {
    ctx.c.fill_rounded(rect, 8.0, ctx.c.palette.section);
    ctx.c.outline_rounded(rect, 8.0, ctx.c.palette.divider, 1.0);
}

fn fit_button_width(ctx: &PaintCtx, label: &str) -> f32 {
    (settings_d2d::measure_width(ctx.c.write, &ctx.c.formats.button, label) + 28.0)
        .ceil()
        .clamp(84.0, SECTION_INNER_WIDTH)
}

#[allow(clippy::too_many_arguments)]
fn paint_standard_page(
    ctx: &mut PaintCtx,
    page: Page,
    left: f32,
    start_y: f32,
    settings: &ClientSettings,
    servers: &[SavedServerRow],
    about_bitmap: Option<&ID2D1Bitmap>,
    system_rows: &[(String, String, InfoTone)],
    sysinfo_copied: bool,
    mcp_result: &str,
    mcp_is_error: bool,
    mcp_is_busy: bool,
) -> f32 {
    let mut y = start_y;
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;

    for section in group_sections(settings_form::items(page)) {
        if let Some(header) = section.header {
            ctx.c.text(pick(header), Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, 20.0), &ctx.c.formats.heading, ctx.c.palette.secondary);
            y += 24.0;
        }

        // Compute total card height first so we can draw the grouped card container cleanly.
        let mut row_heights = Vec::with_capacity(section.items.len());
        let mut legend_h_opt = None;
        let mut card_h = 0.0;
        for item in &section.items {
            if matches!(item.field, Field::ShortcutScope(_)) && legend_h_opt.is_none() {
                let lh = settings_d2d::legend_height(inner_w, 3) + SECTION_ROW_PAD_Y * 2.0;
                legend_h_opt = Some(lh);
                card_h += lh;
            }
            let rh = measure_item_row_height(ctx.c.write, ctx.c.formats, item, settings);
            row_heights.push(rh);
            card_h += rh;
        }

        paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, card_h));
        let mut row_y = y;
        let mut drew_row = false;
        let mut drew_legend = false;

        for (item, row_h) in section.items.iter().zip(row_heights) {
            let field = item.field;
            let label = pick(item.label);
            let enabled = field.is_enabled(settings);
            let value = field.get(settings);

            if matches!(field, Field::ShortcutScope(_)) && !drew_legend {
                drew_legend = true;
                let lh = legend_h_opt.unwrap_or(0.0);
                if drew_row {
                    ctx.c.line((inner_x, row_y), (inner_x + inner_w, row_y), ctx.c.palette.divider, 1.0);
                }
                let legend = settings_form::scope_legend();
                let names: Vec<(&str, &str)> = legend.iter().map(|(pic, text)| (*pic, pick(*text))).collect();
                settings_d2d::paint_legend(&ctx.c, inner_x, row_y + SECTION_ROW_PAD_Y, inner_w, &names);
                row_y += lh;
                drew_row = true;
            }

            if drew_row {
                ctx.c.line((inner_x, row_y), (inner_x + inner_w, row_y), ctx.c.palette.divider, 1.0);
            }
            let cy = row_y + SECTION_ROW_PAD_Y;

            match field.control() {
                Control::Toggle => {
                    let row = Rect::new(inner_x, cy, inner_w, CONTROL_HEIGHT);
                    ctx.draw_checkbox(row, label, value != 0, enabled, Action::Toggle(field));
                }
                Control::Choice(choices)
                    if settings_form::card_metrics(field.preview(), choices.len(), inner_w as i32).is_some() =>
                {
                    let metrics = settings_form::card_metrics(field.preview(), choices.len(), inner_w as i32).expect("checked");
                    let title_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.wrap, label, inner_w).max(20.0);
                    ctx.c.text(label, Rect::new(inner_x, cy, inner_w, title_h), &ctx.c.formats.wrap, ctx.c.palette.text);
                    let cards_y = cy + title_h + 8.0;
                    for (option, choice) in choices.iter().enumerate() {
                        let cx = inner_x + option as f32 * (metrics.width + settings_form::CARD_GAP) as f32;
                        let card_rect = Rect::new(cx, cards_y, metrics.width as f32, metrics.height as f32);
                        let action = Action::CardOption(field, option);
                        let hovered = ctx.register(card_rect, action.clone());
                        let focused = ctx.is_focused(&action);
                        settings_d2d::paint_card(
                            &ctx.c,
                            card_rect,
                            field,
                            option as i32,
                            pick(*choice),
                            value == option as i32,
                            hovered,
                            focused,
                        );
                    }
                }
                Control::Choice(choices) => {
                    let top_row_h = if matches!(field, Field::ShortcutScope(_)) {
                        let Field::ShortcutScope(shortcut) = field else { unreachable!() };
                        let rect = Rect::new(inner_x, cy, LABEL_WIDTH, CONTROL_HEIGHT);
                        settings_d2d::paint_caps_label(&ctx.c, rect, settings_form::shortcut_caps(shortcut), settings_form::shortcut_description(label));
                        CONTROL_HEIGHT
                    } else {
                        let h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.wrap, label, LABEL_WIDTH).max(22.0);
                        let label_y = if h <= CONTROL_HEIGHT { cy + (CONTROL_HEIGHT - h) / 2.0 } else { cy };
                        ctx.c.text(label, Rect::new(inner_x, label_y, LABEL_WIDTH, h), &ctx.c.formats.wrap, ctx.c.palette.text);
                        CONTROL_HEIGHT.max(h)
                    };
                    let chosen = usize::try_from(value).ok().and_then(|i| choices.get(i)).map(|t| pick(*t)).unwrap_or("");
                    let combo_x = inner_x + LABEL_WIDTH + 10.0;
                    let combo_w = (inner_w - LABEL_WIDTH - 10.0).max(120.0);
                    let combo_y = cy + (top_row_h - CONTROL_HEIGHT) / 2.0;
                    ctx.draw_dropdown(Rect::new(combo_x, combo_y, combo_w, CONTROL_HEIGHT), chosen, enabled, Action::ChoiceMenu(field));

                    if field.preview() == Some(settings_form::Preview::ModifierKeys) {
                        settings_d2d::paint_modifier_keys(&ctx.c, combo_x, cy + top_row_h + 8.0, value);
                    }
                }
                Control::Percent { min, max, step } => {
                    let inner_h = row_h - SECTION_ROW_PAD_Y * 2.0;
                    let has_faded = field.preview() == Some(settings_form::Preview::FadedWindow);
                    let label_w = if has_faded { 168.0 } else { LABEL_WIDTH };
                    let label_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.wrap, label, label_w).max(20.0);
                    ctx.c.text(label, Rect::new(inner_x, cy + (inner_h - label_h) / 2.0, label_w, label_h), &ctx.c.formats.wrap, ctx.c.palette.text);

                    let mut right_x = inner_x + label_w + 10.0;
                    if has_faded {
                        let preview_w = 64.0;
                        let preview_h = preview_w * 100.0 / 160.0;
                        settings_d2d::paint_faded_window(&ctx.c, right_x, cy + (inner_h - preview_h) / 2.0, preview_w, value as f32 / 100.0);
                        right_x += preview_w + 10.0;
                    }
                    let pct_w = 40.0;
                    let slider_w = (inner_x + inner_w - pct_w - 6.0 - right_x).max(80.0);
                    let slider_rect = Rect::new(right_x, cy + (inner_h - CONTROL_HEIGHT) / 2.0, slider_w, CONTROL_HEIGHT);
                    ctx.draw_slider(slider_rect, field, value, min, max, step, enabled);
                    let pct = format!("{value}%");
                    ctx.c.text(&pct, Rect::new(inner_x + inner_w - pct_w, cy + (inner_h - CONTROL_HEIGHT) / 2.0, pct_w, CONTROL_HEIGHT), &ctx.c.formats.body_right_vcenter, ctx.c.palette.text);
                }
                Control::Button(caption) => {
                    let btn_label = pick(caption);
                    let btn_w = fit_button_width(ctx, btn_label).min(160.0);
                    let label_w = (inner_w - btn_w - 12.0).max(120.0);
                    let text = if field == Field::IdentifyKeyboard { connected_keyboard_line(settings) } else { label.to_string() };
                    let label_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.wrap, &text, label_w).max(20.0);
                    let inner_h = row_h - SECTION_ROW_PAD_Y * 2.0;
                    ctx.c.text(&text, Rect::new(inner_x, cy + (inner_h - label_h) / 2.0, label_w, label_h), &ctx.c.formats.wrap, ctx.c.palette.text);
                    let btn_rect = Rect::new(inner_x + inner_w - btn_w, cy + (inner_h - CONTROL_HEIGHT) / 2.0, btn_w, CONTROL_HEIGHT);
                    ctx.draw_button(btn_rect, btn_label, Action::Button(field), enabled, false);
                }
            }

            row_y += row_h;
            drew_row = true;
        }

        y += card_h;
        if let Some(footer) = section.footer {
            let note_text = pick(footer);
            let note_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, note_text, CONTENT_WIDTH - 8.0);
            ctx.c.text(note_text, Rect::new(left + 4.0, y + 6.0, CONTENT_WIDTH - 8.0, note_h), &ctx.c.formats.note, ctx.c.palette.secondary);
            y += 6.0 + note_h;
        }
        y += SECTION_GAP;
    }

    match page {
        Page::Servers => paint_servers_page(ctx, left, y, servers),
        Page::GameController => gamepad_page::paint_page(ctx, left, y),
        Page::Mcp => paint_mcp_page(ctx, left, y, mcp_result, mcp_is_error, mcp_is_busy),
        Page::Updates => paint_updates_page(ctx, left, y),
        Page::About => paint_about_page(ctx, left, y, about_bitmap, system_rows, sysinfo_copied),
        _ => y,
    }
}

fn paint_servers_page(ctx: &mut PaintCtx, left: f32, y: f32, servers: &[SavedServerRow]) -> f32 {
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;
    let card_h = if servers.is_empty() { 48.0 } else { servers.len() as f32 * SERVER_ROW_HEIGHT };
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, card_h));

    if servers.is_empty() {
        ctx.c.text(pick(settings_form::NO_SAVED_SERVERS), Rect::new(inner_x, y, inner_w, card_h), &ctx.c.formats.body_vcenter, ctx.c.palette.secondary);
    } else {
        for (row, server) in servers.iter().enumerate() {
            let row_y = y + row as f32 * SERVER_ROW_HEIGHT;
            if row > 0 {
                ctx.c.line((inner_x, row_y), (inner_x + inner_w, row_y), ctx.c.palette.divider, 1.0);
            }
            let icon_rect = Rect::new(inner_x, row_y + (SERVER_ROW_HEIGHT - SERVER_ICON_SIZE) / 2.0, SERVER_ICON_SIZE, SERVER_ICON_SIZE);
            ctx.c.server_icon(icon_rect, server.platform);
            let forget_label = pick(settings_form::FORGET);
            let forget_w = fit_button_width(ctx, forget_label).min(FORGET_WIDTH);
            let text_left = inner_x + SERVER_ICON_SIZE + 12.0;
            let text_width = (inner_w - forget_w - 12.0 - (SERVER_ICON_SIZE + 12.0)).max(80.0);
            ctx.c.text(&server.name, Rect::new(text_left, row_y + 8.0, text_width, 20.0), &ctx.c.formats.body, ctx.c.palette.text);
            let mut detail = format!("{}:{}", server.host, server.port);
            if server.last_connected > 0 {
                detail += &format!("  ·  {}", date_and_time(server.last_connected));
            }
            ctx.c.text(&detail, Rect::new(text_left, row_y + 29.0, text_width, 18.0), &ctx.c.formats.note, ctx.c.palette.secondary);
            let forget_rect = Rect::new(inner_x + inner_w - forget_w, row_y + (SERVER_ROW_HEIGHT - 28.0) / 2.0, forget_w, 28.0);
            ctx.draw_button_destructive(forget_rect, forget_label, Action::ForgetServer(row), true);
        }
    }

    let note = pick(settings_form::SERVERS_NOTE);
    let note_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, note, CONTENT_WIDTH - 8.0);
    ctx.c.text(note, Rect::new(left + 4.0, y + card_h + 6.0, CONTENT_WIDTH - 8.0, note_h), &ctx.c.formats.note, ctx.c.palette.secondary);
    y + card_h + 6.0 + note_h + SECTION_GAP
}

fn paint_mcp_page(ctx: &mut PaintCtx, left: f32, mut y: f32, result: &str, is_error: bool, is_busy: bool) -> f32 {
    let language = crate::add_server::language();
    let helper = mcp_helper();
    let has_helper = helper.is_some();
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;
    let btn_h = 26.0;
    let row_h = 46.0;

    // Section 1: MCP Server, helper path, divider, Copy Path.
    let s1_top = y;
    let s1_h = 108.0;
    paint_section_card(ctx, Rect::new(left, s1_top, CONTENT_WIDTH, s1_h));
    ctx.c.text(pick(mcp_setup::MCP_SERVER), Rect::new(inner_x, s1_top + 12.0, inner_w, 20.0), &ctx.c.formats.body, ctx.c.palette.text);
    let shown = helper.as_ref().map_or_else(|| mcp_setup::not_found(language), |path| path.display().to_string());
    ctx.c.text(&shown, Rect::new(inner_x, s1_top + 34.0, inner_w, 20.0), &ctx.c.formats.body, ctx.c.palette.secondary);
    let div1_y = s1_top + 62.0;
    ctx.c.line((inner_x, div1_y), (inner_x + inner_w, div1_y), ctx.c.palette.divider, 1.0);
    let copy_path_label = pick(mcp_setup::COPY_PATH);
    ctx.draw_button(
        Rect::new(inner_x, div1_y + (row_h - btn_h) / 2.0, fit_button_width(ctx, copy_path_label), btn_h),
        copy_path_label,
        Action::McpCopyPath,
        has_helper,
        false,
    );
    y = s1_top + s1_h + 6.0;

    // Footer below Section 1 (matching Mac MCPSettingsView).
    let tagline = pick(mcp_setup::TAGLINE);
    let tag_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, tagline, CONTENT_WIDTH - 8.0);
    ctx.c.text(tagline, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, tag_h), &ctx.c.formats.note, ctx.c.palette.secondary);
    y += tag_h + SECTION_GAP;

    // Section 2: Copy Claude Code Command, Copy Claude Desktop JSON.
    let s2_top = y;
    let s2_h = row_h * 2.0;
    paint_section_card(ctx, Rect::new(left, s2_top, CONTENT_WIDTH, s2_h));
    for (idx, (action, label)) in [
        (Action::McpCopyCommand, mcp_setup::COPY_CLAUDE_CODE),
        (Action::McpCopyJson, mcp_setup::COPY_CLAUDE_DESKTOP),
    ]
    .into_iter()
    .enumerate()
    {
        let row_y = s2_top + idx as f32 * row_h;
        if idx > 0 {
            ctx.c.line((inner_x, row_y), (inner_x + inner_w, row_y), ctx.c.palette.divider, 1.0);
        }
        let text = pick(label);
        ctx.draw_button(
            Rect::new(inner_x, row_y + (row_h - btn_h) / 2.0, fit_button_width(ctx, text), btn_h),
            text,
            action,
            has_helper,
            false,
        );
    }
    y = s2_top + s2_h + SECTION_GAP;

    // Section 3: Open Configuration File, Show in File Explorer, Check Configuration (+ result only when present).
    let s3_top = y;
    let result_text_h = if result.is_empty() {
        0.0
    } else {
        measure_wrapped_height(ctx.c.write, &ctx.c.formats.mono, result, inner_w - 72.0).max(24.0)
    };
    let result_extra = if result.is_empty() { 0.0 } else { result_text_h + 24.0 };
    let s3_h = row_h * 3.0 + result_extra;
    paint_section_card(ctx, Rect::new(left, s3_top, CONTENT_WIDTH, s3_h));
    let action_enabled = has_helper && !is_busy;
    for (idx, (action, label)) in [
        (Action::McpOpen, mcp_setup::OPEN_CONFIGURATION),
        (Action::McpReveal, mcp_setup::SHOW_IN_EXPLORER),
        (Action::McpCheck, mcp_setup::CHECK_CONFIGURATION),
    ]
    .into_iter()
    .enumerate()
    {
        let row_y = s3_top + idx as f32 * row_h;
        if idx > 0 {
            ctx.c.line((inner_x, row_y), (inner_x + inner_w, row_y), ctx.c.palette.divider, 1.0);
        }
        let text = pick(label);
        ctx.draw_button(
            Rect::new(inner_x, row_y + (row_h - btn_h) / 2.0, fit_button_width(ctx, text), btn_h),
            text,
            action,
            action_enabled,
            false,
        );
    }
    if !result.is_empty() {
        let res_y = s3_top + row_h * 3.0;
        ctx.c.line((inner_x, res_y), (inner_x + inner_w, res_y), ctx.c.palette.divider, 1.0);
        let fg = if is_error && !ctx.c.high_contrast { ctx.c.palette.danger } else { ctx.c.palette.secondary };
        ctx.c.text(result, Rect::new(inner_x, res_y + 12.0, inner_w - 72.0, result_text_h), &ctx.c.formats.mono, fg);
        let copy_rect = Rect::new(inner_x + inner_w - 64.0, res_y + 10.0, 64.0, 24.0);
        ctx.draw_button(copy_rect, dm_client_core::localized::tr(crate::add_server::language(), "Copy"), Action::McpCopyResult, true, false);
    }
    s3_top + s3_h + SECTION_GAP
}

fn paint_updates_page(ctx: &mut PaintCtx, left: f32, y: f32) -> f32 {
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;
    let row_h = UPDATE_ROW_HEIGHT;

    // Section 1: the version, the last check, Check for Updates….
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, row_h * 3.0));
    let last_checked = updater::last_check().map_or_else(|| pick(settings_form::NEVER).to_string(), date_and_time);
    let rows = [(settings_form::CURRENT_VERSION, env!("CARGO_PKG_VERSION").to_string()), (settings_form::LAST_CHECKED, last_checked)];
    for (index, (label, value)) in rows.iter().enumerate() {
        let row = Rect::new(inner_x, y + index as f32 * row_h, inner_w, row_h);
        ctx.c.text(pick(*label), row, &ctx.c.formats.body_vcenter, ctx.c.palette.text);
        ctx.c.text(value, row, &ctx.c.formats.body_right_vcenter, ctx.c.palette.secondary);
        ctx.c.line((inner_x, row.y + row_h), (inner_x + inner_w, row.y + row_h), ctx.c.palette.divider, 1.0);
    }
    let label = pick(settings_form::CHECK_FOR_UPDATES);
    let button = Rect::new(inner_x, y + 2.0 * row_h + (row_h - CONTROL_HEIGHT) / 2.0, fit_button_width(ctx, label), CONTROL_HEIGHT);
    ctx.draw_button(button, label, Action::CheckForUpdates, true, false);

    // Section 2: the automatic check and why to update everything together.
    let y = y + row_h * 3.0 + SECTION_GAP;
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, row_h));
    ctx.draw_checkbox(
        Rect::new(inner_x, y + (row_h - CONTROL_HEIGHT) / 2.0, inner_w, CONTROL_HEIGHT),
        pick(settings_form::CHECK_AUTOMATICALLY),
        updater::checks_automatically(),
        true,
        Action::ToggleAutomaticUpdateChecks,
    );
    let note = pick(settings_form::UPDATES_NOTE);
    let note_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, note, CONTENT_WIDTH - 8.0);
    ctx.c.text(note, Rect::new(left + 4.0, y + row_h + 6.0, CONTENT_WIDTH - 8.0, note_h), &ctx.c.formats.note, ctx.c.palette.secondary);
    y + row_h + 6.0 + note_h + SECTION_GAP
}

fn paint_about_page(
    ctx: &mut PaintCtx,
    left: f32,
    mut y: f32,
    about_bitmap: Option<&ID2D1Bitmap>,
    system_rows: &[(String, String, InfoTone)],
    sysinfo_copied: bool,
) -> f32 {
    let language = crate::add_server::language();
    y += ABOUT_TOP_MARGIN;
    if let Some(bitmap) = about_bitmap {
        let icon_x = left + (CONTENT_WIDTH - ABOUT_ICON_SIZE) / 2.0;
        ctx.c.bitmap(bitmap, Rect::new(icon_x, y, ABOUT_ICON_SIZE, ABOUT_ICON_SIZE));
    }
    y += ABOUT_ICON_SIZE + 12.0;
    ctx.c.text("DeskMelt", Rect::new(left, y, CONTENT_WIDTH, 26.0), &ctx.c.formats.about_title, ctx.c.palette.text);
    y += 30.0;
    let version = settings_form::about_version(language, env!("CARGO_PKG_VERSION"), dm_protocol::PROTOCOL_VERSION);
    ctx.c.text(&version, Rect::new(left, y, CONTENT_WIDTH, 22.0), &ctx.c.formats.about_sub, ctx.c.palette.secondary);
    y += 26.0;
    let tagline = pick(settings_form::ABOUT_TAGLINE);
    let tagline_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.about_sub, tagline, CONTENT_WIDTH);
    ctx.c.text(tagline, Rect::new(left, y, CONTENT_WIDTH, tagline_h), &ctx.c.formats.about_sub, ctx.c.palette.secondary);
    y += tagline_h + 22.0;

    // Section header with compact icon copy button (same glyph as server tray panel)
    let heading = dm_client_core::localized::tr(language, "System Information");
    ctx.c.text(heading, Rect::new(left + 4.0, y + 4.0, CONTENT_WIDTH - 40.0, 22.0), &ctx.c.formats.heading, ctx.c.palette.secondary);
    let copy_rect = Rect::new(left + CONTENT_WIDTH - 28.0, y, 28.0, 28.0);
    let copy_glyph = if sysinfo_copied { "\u{E73E}" } else { "\u{E8C8}" };
    let copy_col = if sysinfo_copied && !ctx.c.high_contrast { ctx.c.palette.success } else { ctx.c.palette.secondary };
    ctx.draw_icon_button(copy_rect, copy_glyph, copy_col, Action::CopySystemInfo);
    y += 30.0;

    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;
    let label_w = 150.0;
    let val_w = inner_w - label_w - 10.0;
    let row_heights: Vec<f32> = system_rows
        .iter()
        .map(|(_, value, _)| {
            let vh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.info_value, value, val_w).max(20.0);
            (vh + 20.0).max(40.0)
        })
        .collect();
    let card_h: f32 = row_heights.iter().sum();
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, card_h));
    let mut ry = y;
    for (index, ((label, value, tone), rh)) in system_rows.iter().zip(row_heights.iter()).enumerate() {
        if index > 0 {
            ctx.c.line((inner_x, ry), (inner_x + inner_w, ry), ctx.c.palette.divider, 1.0);
        }
        let vh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.info_value, value, val_w).max(20.0);
        let vy = ry + (*rh - vh) / 2.0;
        ctx.c.text(label, Rect::new(inner_x, ry, label_w, *rh), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
        let col = if ctx.c.high_contrast {
            ctx.c.palette.text
        } else {
            match tone {
                InfoTone::Neutral => ctx.c.palette.secondary,
                InfoTone::Success => ctx.c.palette.success,
                InfoTone::Warning => ctx.c.palette.warning,
                InfoTone::Danger => ctx.c.palette.danger,
            }
        };
        ctx.c.text(value, Rect::new(inner_x + label_w + 10.0, vy, val_w, vh), &ctx.c.formats.info_value, col);
        ry += *rh;
    }
    y + card_h + SECTION_GAP
}

fn paint_extra_page(ctx: &mut PaintCtx, left: f32, top: f32, settings: &ClientSettings) -> f32 {
    match EXTRA.with(Cell::get) {
        ExtraPage::KeyMap => paint_key_map_page(ctx, left, top, settings),
        ExtraPage::Identify => paint_identify_page(ctx, left, top, settings),
        ExtraPage::PadProfile(id) => gamepad_page::paint_profile(ctx, left, top, id),
        ExtraPage::PadKey(_, control) => gamepad_page::paint_picker(ctx, left, top, control),
    }
}

fn paint_key_map_page(ctx: &mut PaintCtx, left: f32, mut y: f32, settings: &ClientSettings) -> f32 {
    let language = crate::add_server::language();
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;
    let (platform, adding, target_index) = KEY_MAP.with(|state| {
        let s = state.borrow();
        (s.platform, s.adding.as_ref().map(|a| (a.from, a.switched_on, a.message)), s.target_index)
    });

    let back_label = pick(settings_form::KEY_MAPPING_BACK);
    ctx.draw_button(Rect::new(left, y, fit_button_width(ctx, back_label), 28.0), back_label, Action::KeyMapBack, true, false);
    y += 40.0;

    ctx.c.text(dm_client_core::localized::tr(crate::add_server::language(), "Key Mapping"), Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, 20.0), &ctx.c.formats.heading, ctx.c.palette.secondary);
    y += 26.0;

    // Platform switcher card + footer note.
    let seg_card_h = 52.0;
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, seg_card_h));
    let is_windows = platform == dm_protocol::ServerPlatform::Windows;
    let seg_w = (inner_w - 8.0) / 2.0;
    for (index, (plat, text)) in [
        (dm_protocol::ServerPlatform::MacOs, settings_form::KEY_MAPPING_MAC_SERVERS),
        (dm_protocol::ServerPlatform::Windows, settings_form::KEY_MAPPING_WINDOWS_SERVERS),
    ]
    .into_iter()
    .enumerate()
    {
        let rect = Rect::new(inner_x + index as f32 * (seg_w + 8.0), y + 12.0, seg_w, 28.0);
        let selected = is_windows == (index == 1);
        ctx.draw_button(rect, pick(text), Action::KeyMapPlatform(plat), true, selected);
    }
    y += seg_card_h + 6.0;

    let note = pick(settings_form::KEY_MAPPING_NOTE);
    let note_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, note, CONTENT_WIDTH - 8.0);
    ctx.c.text(note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, note_h), &ctx.c.formats.note, ctx.c.palette.secondary);
    y += note_h + SECTION_GAP;

    // Rules list card.
    let rules = crate::key_remap::all().rules(platform).to_vec();
    let remove_label = pick(settings_form::REMOVE_MAPPING);
    let remove_w = fit_button_width(ctx, remove_label).min(90.0);
    let caps_w = (inner_w - remove_w - 12.0).max(120.0);
    let mut rule_rows = Vec::with_capacity(rules.len());
    let mut rules_card_h = 0.0;
    if rules.is_empty() {
        rules_card_h = 46.0;
    } else {
        for rule in &rules {
            let from_name = key_remap::key_name(rule.from);
            let to_caps = key_remap::chord_caps(rule.to);
            let lines = settings_d2d::rule_line_count(ctx.c.write, ctx.c.formats, caps_w, RULE_CAPS_HEIGHT, &from_name, &to_caps);
            let caps_h = RULE_CAPS_HEIGHT + (lines - 1) as f32 * (RULE_CAPS_HEIGHT + RULE_CAPS_LINE_GAP);
            let rh = caps_h.max(28.0) + SECTION_ROW_PAD_Y * 2.0;
            rules_card_h += rh;
            rule_rows.push((from_name, to_caps, caps_h, rh));
        }
    }
    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, rules_card_h));
    if rules.is_empty() {
        ctx.c.text(pick(settings_form::NO_KEYS_MAPPED), Rect::new(inner_x, y, inner_w, rules_card_h), &ctx.c.formats.body_vcenter, ctx.c.palette.secondary);
    } else {
        let mut ry = y;
        for (row, (from_name, to_caps, caps_h, rh)) in rule_rows.into_iter().enumerate() {
            if row > 0 {
                ctx.c.line((inner_x, ry), (inner_x + inner_w, ry), ctx.c.palette.divider, 1.0);
            }
            settings_d2d::paint_rule(&ctx.c, inner_x, ry + (rh - caps_h) / 2.0, caps_w, RULE_CAPS_HEIGHT, &from_name, &to_caps);
            ctx.draw_button_destructive(Rect::new(inner_x + inner_w - remove_w, ry + (rh - 28.0) / 2.0, remove_w, 28.0), remove_label, Action::KeyMapRemove(row), true);
            ry += rh;
        }
    }
    y += rules_card_h + SECTION_GAP;

    // Add-mapping card.
    match adding {
        None => {
            let add_h = 52.0;
            paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, add_h));
            let add_label = pick(settings_form::ADD_MAPPING);
            ctx.draw_button(Rect::new(inner_x, y + 12.0, fit_button_width(ctx, add_label), 28.0), add_label, Action::KeyMapAdd, true, false);
            y += add_h + SECTION_GAP;
        }
        Some((from, switched_on, message)) => {
            let mut body_h = SECTION_ROW_PAD_Y * 2.0;
            let jis_hint = (from.is_none() && settings.keyboard_layout == KeyboardLayout::Automatic && !crate::app::pc_layout().is_jis)
                .then(|| pick(settings_form::KEY_MAPPING_JIS_HINT));
            let ask_text = pick(settings_form::PRESS_KEY_TO_SEND);
            let ask_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, ask_text, inner_w);
            let hint_h = jis_hint.map_or(0.0, |h| measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, h, inner_w));
            match from {
                None => {
                    body_h += 24.0;
                    if jis_hint.is_some() {
                        body_h += 6.0 + hint_h;
                    }
                }
                Some(_) => {
                    body_h += 26.0 + ask_h + 10.0 + 32.0 + 36.0;
                }
            }
            if message.is_some() {
                body_h += 26.0;
            }
            body_h += 38.0; // Cancel button
            paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, body_h));
            let mut cy = y + SECTION_ROW_PAD_Y;
            match from {
                None => {
                    ctx.c.text(pick(settings_form::PRESS_KEY_TO_MAP), Rect::new(inner_x, cy, inner_w, 22.0), &ctx.c.formats.body, ctx.c.palette.text);
                    cy += 24.0;
                    if let Some(hint) = jis_hint {
                        cy += 6.0;
                        ctx.c.text(hint, Rect::new(inner_x, cy, inner_w, hint_h), &ctx.c.formats.note, ctx.c.palette.secondary);
                        cy += hint_h;
                    }
                }
                Some(code) => {
                    let sent_as = settings_form::key_is_sent_as(language, &key_remap::key_name(code));
                    ctx.c.text(&sent_as, Rect::new(inner_x, cy, inner_w, 22.0), &ctx.c.formats.body, ctx.c.palette.text);
                    cy += 26.0;
                    ctx.c.text(ask_text, Rect::new(inner_x, cy, inner_w, ask_h), &ctx.c.formats.note, ctx.c.palette.secondary);
                    cy += ask_h + 10.0;

                    let mod_w = inner_w / 4.0;
                    for (index, flag) in key_remap::MODIFIER_ORDER.iter().enumerate() {
                        let rect = Rect::new(inner_x + index as f32 * mod_w, cy, mod_w - 4.0, 26.0);
                        let checked = switched_on & flag != 0;
                        ctx.draw_checkbox(rect, pick(settings_form::KEY_MAPPING_MODIFIERS[index]), checked, true, Action::KeyMapModifier(index));
                    }
                    cy += 32.0;

                    let targets = key_remap::target_choices();
                    let chosen_name = targets.get(target_index).map(|&c| key_remap::key_name(c)).unwrap_or_default();
                    let use_label = pick(settings_form::KEY_MAPPING_USE_KEY);
                    let use_w = fit_button_width(ctx, use_label).min(175.0);
                    let drop_w = (inner_w - use_w - 10.0).max(160.0);
                    ctx.draw_dropdown(Rect::new(inner_x, cy, drop_w, 28.0), &chosen_name, true, Action::KeyMapTargetMenu);
                    ctx.draw_button(Rect::new(inner_x + drop_w + 10.0, cy, use_w, 28.0), use_label, Action::KeyMapUseTarget, true, false);
                    cy += 36.0;
                }
            }
            if let Some(msg) = message {
                let fg = if ctx.c.high_contrast { ctx.c.palette.text } else { ctx.c.palette.danger };
                ctx.c.text(pick(msg), Rect::new(inner_x, cy + 2.0, inner_w, 22.0), &ctx.c.formats.body, fg);
                cy += 26.0;
            }
            let cancel_label = pick(settings_form::KEY_MAPPING_CANCEL);
            ctx.draw_button(Rect::new(inner_x, cy + 6.0, fit_button_width(ctx, cancel_label), 28.0), cancel_label, Action::KeyMapCancel, true, false);
            y += body_h + SECTION_GAP;
        }
    }
    y
}

fn identify_figure() -> Option<IdentifyFigure> {
    use dm_client_core::keyboard_diagram::Layout;
    let (step, is_waiting) = IDENTIFY.with(|state| {
        let s = state.borrow();
        (s.identification.step(), s.is_waiting)
    });
    match step {
        IdentifyStep::Finished(40) => Some(IdentifyFigure::Found(Layout::Ansi)),
        IdentifyStep::Finished(41) => Some(IdentifyFigure::Found(Layout::Iso)),
        IdentifyStep::Finished(42) => Some(IdentifyFigure::Found(Layout::Jis)),
        IdentifyStep::Finished(_) => None,
        _ if !is_waiting => None,
        IdentifyStep::LeftOfRightShift => Some(IdentifyFigure::LeftOfRightShift),
        IdentifyStep::RightOfLeftShift => Some(IdentifyFigure::RightOfLeftShift),
    }
}

fn paint_identify_page(ctx: &mut PaintCtx, left: f32, mut y: f32, settings: &ClientSettings) -> f32 {
    let language = crate::add_server::language();
    let inner_x = left + SECTION_PAD_X;
    let inner_w = SECTION_INNER_WIDTH;
    let (found, is_wrong, is_automatic, is_waiting, step) = IDENTIFY.with(|state| {
        let s = state.borrow();
        (s.found(), s.is_wrong, s.is_automatic, s.is_waiting, s.identification.step())
    });

    let (action, text) = if is_automatic {
        (Action::IdentifySkip, settings_form::IDENTIFY_SKIP)
    } else {
        (Action::KeyMapBack, settings_form::KEY_MAPPING_BACK)
    };
    let back_label = pick(text);
    ctx.draw_button(Rect::new(left, y, fit_button_width(ctx, back_label), 28.0), back_label, action, true, false);
    y += 40.0;

    ctx.c.text(pick(settings_form::IDENTIFY_KEYBOARD), Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, 20.0), &ctx.c.formats.heading, ctx.c.palette.secondary);
    y += 26.0;

    let why_h = if is_automatic {
        measure_wrapped_height(ctx.c.write, &ctx.c.formats.wrap, pick(settings_form::IDENTIFY_WHY), inner_w)
    } else {
        0.0
    };
    let kept = connected_keyboard_line(settings);
    let prompt = match (found, step) {
        (Some(result), _) => settings_form::identify_result(language, pick(settings_form::identification_name(Some(result)))),
        (None, IdentifyStep::LeftOfRightShift) => pick(settings_form::IDENTIFY_LEFT_OF_RIGHT_SHIFT).to_string(),
        _ => pick(settings_form::IDENTIFY_RIGHT_OF_LEFT_SHIFT).to_string(),
    };
    let prompt = if found.is_none() && !is_waiting { pick(settings_form::IDENTIFY_PAUSED).to_string() } else { prompt };
    let prompt_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.wrap, &prompt, inner_w);
    let figure = identify_figure();
    let fig_h = figure.as_ref().map_or(0.0, |f| settings_d2d::identify_height(f, IDENT_FIGURE_WIDTH));
    let show_wrong = is_wrong && found.is_none() && is_waiting;
    let show_buttons = found.is_some() || !is_waiting;

    let mut card_h = SECTION_ROW_PAD_Y * 2.0 + 26.0 + prompt_h;
    if is_automatic {
        card_h += why_h + 10.0;
    }
    if figure.is_some() {
        card_h += 12.0 + fig_h;
    }
    if show_wrong {
        card_h += 28.0;
    }
    if show_buttons {
        card_h += 42.0;
    }

    paint_section_card(ctx, Rect::new(left, y, CONTENT_WIDTH, card_h));
    let mut cy = y + SECTION_ROW_PAD_Y;

    if is_automatic {
        ctx.c.text(pick(settings_form::IDENTIFY_WHY), Rect::new(inner_x, cy, inner_w, why_h), &ctx.c.formats.wrap, ctx.c.palette.text);
        cy += why_h + 10.0;
    }
    // Opened from the settings with something kept: the kept result can be forgotten here (G-98).
    let forget_w = if !is_automatic && settings.pc_keyboard_identification().is_some() {
        let forget_label = pick(settings_form::IDENTIFY_FORGET);
        let w = fit_button_width(ctx, forget_label);
        ctx.draw_button_destructive(Rect::new(inner_x + inner_w - w, cy - 4.0, w, 28.0), forget_label, Action::IdentifyForget, true);
        w + 10.0
    } else {
        0.0
    };
    ctx.c.text(&kept, Rect::new(inner_x, cy, inner_w - forget_w, 20.0), &ctx.c.formats.body, ctx.c.palette.secondary);
    cy += 26.0;
    ctx.c.text(&prompt, Rect::new(inner_x, cy, inner_w, prompt_h), &ctx.c.formats.wrap, ctx.c.palette.text);
    cy += prompt_h;

    if let Some(figure) = figure {
        cy += 12.0;
        settings_d2d::paint_identify(&ctx.c, inner_x, cy, IDENT_FIGURE_WIDTH, &figure);
        cy += fig_h;
    }
    if show_wrong {
        let fg = if ctx.c.high_contrast { ctx.c.palette.text } else { ctx.c.palette.danger };
        ctx.c.text(pick(settings_form::IDENTIFY_WRONG_KEY), Rect::new(inner_x, cy + 6.0, inner_w, 22.0), &ctx.c.formats.body, fg);
        cy += 28.0;
    }
    if show_buttons {
        let again_label = pick(settings_form::IDENTIFY_START_OVER);
        let again_w = fit_button_width(ctx, again_label);
        ctx.draw_button(Rect::new(inner_x, cy + 12.0, again_w, 28.0), again_label, Action::IdentifyAgain, true, false);
        if found.is_some() {
            let done_label = pick(settings_form::IDENTIFY_DONE);
            ctx.draw_button(Rect::new(inner_x + again_w + 10.0, cy + 12.0, fit_button_width(ctx, done_label), 28.0), done_label, Action::IdentifyDone, true, true);
        }
    }
    y + card_h + SECTION_GAP
}

// MARK: Scrolling, sliders & dropdown popup menus

fn client_height_dip(hwnd: HWND, scale: f32) -> f32 {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    client.bottom.max(1) as f32 / scale
}

fn scroll_by(delta_dip: f32) {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        let height = client_height_dip(state.hwnd, state.scale);
        let max_scroll = (state.content_height - height).max(0.0);
        let next = (state.scroll + delta_dip).clamp(0.0, max_scroll);
        if (next - state.scroll).abs() < 0.01 {
            return None;
        }
        state.scroll = next;
        Some(state.hwnd)
    });
    if let Some(hwnd) = hwnd {
        invalidate(hwnd);
    }
}

fn reveal_rect(rect: Rect) {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        let height = client_height_dip(state.hwnd, state.scale);
        let max_scroll = (state.content_height - height).max(0.0);
        let top = rect.y - MARGIN;
        let bottom = rect.y + rect.h + MARGIN;
        let next = if top < 0.0 {
            (state.scroll + top).clamp(0.0, max_scroll)
        } else if bottom > height {
            (state.scroll + (bottom - height)).clamp(0.0, max_scroll)
        } else {
            state.scroll
        };
        if (next - state.scroll).abs() > 0.5 {
            state.scroll = next;
            Some(state.hwnd)
        } else {
            None
        }
    });
    if let Some(hwnd) = hwnd {
        invalidate(hwnd);
    }
}

fn slider_value_at(track: Rect, x: f32, min: i32, max: i32, step: i32) -> i32 {
    let r = SLIDER_THUMB_RADIUS;
    let span = (track.w - r * 2.0).max(1.0);
    let frac = ((x - track.x - r) / span).clamp(0.0, 1.0);
    let raw = min as f32 + (max - min) as f32 * frac;
    let snapped = min + (((raw - min as f32) / step as f32).round() as i32) * step;
    snapped.clamp(min, max)
}

fn begin_slider_drag(window: HWND, x: f32, y: f32) -> Option<(Field, i32)> {
    let found = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        let (field, track, min, max, step) = state.slider_tracks.iter().find(|(_, r, ..)| r.contains(x, y)).copied()?;
        state.dragging_slider = Some(SliderDrag { field, track, min, max, step });
        state.focus = Some(Action::Slider(field));
        state.shows_keyboard_focus = false;
        let val = slider_value_at(track, x, min, max, step);
        field.set(&mut state.settings, val);
        Some((field, val))
    })?;
    unsafe {
        let _ = SetFocus(Some(window));
        SetCapture(window);
    }
    invalidate(window);
    Some(found)
}

fn drag_slider_to(x: f32) {
    let update = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        let drag = state.dragging_slider.as_ref()?;
        let val = slider_value_at(drag.track, x, drag.min, drag.max, drag.step);
        if drag.field.get(&state.settings) == val {
            return None;
        }
        let field = drag.field;
        field.set(&mut state.settings, val);
        Some((state.hwnd, field, val))
    });
    if let Some((hwnd, field, val)) = update {
        invalidate(hwnd);
        crate::app::preview_settings(|settings| field.set(settings, val));
    }
}

fn end_slider_drag(releases_capture: bool) {
    let finished = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        let drag = state.dragging_slider.take()?;
        Some((drag.field, drag.field.get(&state.settings)))
    });
    if let Some((field, val)) = finished {
        if releases_capture {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        crate::app::change_settings(|settings| field.set(settings, val));
    }
}

fn begin_scrollbar_drag(window: HWND, x: f32, y: f32) -> bool {
    enum Hit {
        Thumb,
        Page(f32),
    }
    let hit = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        let track = state.scrollbar_track?;
        let thumb = state.scrollbar_thumb?;
        if !track.contains(x, y) {
            return None;
        }
        if thumb.contains(x, y) {
            state.dragging_scrollbar = Some((y, state.scroll));
            Some(Hit::Thumb)
        } else {
            let page = client_height_dip(state.hwnd, state.scale) * 0.85;
            Some(Hit::Page(if y < thumb.y { -page } else { page }))
        }
    });
    match hit {
        Some(Hit::Thumb) => {
            unsafe { SetCapture(window) };
            invalidate(window);
            true
        }
        Some(Hit::Page(delta)) => {
            scroll_by(delta);
            true
        }
        None => false,
    }
}

fn drag_scrollbar_to(y: f32) {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        let (start_y, start_scroll) = state.dragging_scrollbar?;
        let track = state.scrollbar_track?;
        let thumb = state.scrollbar_thumb?;
        let height = client_height_dip(state.hwnd, state.scale);
        let max_scroll = (state.content_height - height).max(0.0);
        let travel = (track.h - thumb.h).max(1.0);
        let delta_scroll = ((y - start_y) / travel) * max_scroll;
        state.scroll = (start_scroll + delta_scroll).clamp(0.0, max_scroll);
        Some(state.hwnd)
    });
    if let Some(hwnd) = hwnd {
        invalidate(hwnd);
    }
}

fn end_scrollbar_drag(releases_capture: bool) {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.dragging_scrollbar.take()?;
        Some(state.hwnd)
    });
    if let Some(hwnd) = hwnd {
        if releases_capture {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        invalidate(hwnd);
    }
}

/// Shows a native Win32 popup menu themed with `MenuTheme` anchored below `anchor_rect` (DIPs).
/// Must never be called while `WINDOW` is borrowed (`TrackPopupMenu` runs a nested modal loop).
fn show_dropdown_menu(hwnd: HWND, scale: f32, anchor: Rect, items: &[String], current: usize, action: Action) -> Option<usize> {
    WINDOW.with(|slot| {
        if let Some(state) = slot.borrow_mut().as_mut() {
            state.open_combo = Some(action);
        }
    });
    invalidate(hwnd);

    let mut at = POINT {
        x: (anchor.x * scale).round() as i32,
        y: ((anchor.y + anchor.h + 2.0) * scale).round() as i32,
    };
    let chosen = unsafe {
        let _ = ClientToScreen(hwnd, &mut at);
        let Ok(menu) = CreatePopupMenu() else { return None };
        for (index, label) in items.iter().enumerate() {
            // Escape `&` so Win32 menus do not interpret it as an accelerator underline.
            let escaped = HSTRING::from(label.replace('&', "&&"));
            let flags = if index == current { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(menu, flags, index + 1, PCWSTR(escaped.as_ptr()));
        }
        let dpi = GetDpiForWindow(hwnd).max(96);
        let mut theme = MenuTheme::default();
        theme.apply(menu, dpi);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        drop(theme);
        usize::try_from(picked.0).ok().and_then(|id| id.checked_sub(1)).filter(|&i| i < items.len())
    };

    WINDOW.with(|slot| {
        if let Some(state) = slot.borrow_mut().as_mut() {
            state.open_combo = None;
        }
    });
    invalidate(hwnd);
    chosen
}

// MARK: Actions & page state

fn select_page(page: usize) {
    let leaving_extra = WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|s| page != s.page_list.len()));
    if leaving_extra {
        leave_key_map();
    }
    let target = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.page = page;
        state.scroll = 0.0;
        state.hover = None;
        // An item of the old page must not stay focused: Space / Enter would run it from the new page.
        if !state.focus.as_ref().is_some_and(Action::is_sidebar) {
            state.focus = None;
        }
        if page < state.page_list.len() {
            state.servers = crate::app::saved_servers();
        }
        Some((state.hwnd, state.page_list.get(page) == Some(&Page::About)))
    });
    if let Some((hwnd, is_about)) = target {
        if is_about {
            spawn_tailscale_probe(hwnd);
        }
        invalidate(hwnd);
    }
}

fn act(action: Action, anchor: Option<Rect>) {
    match action.clone() {
        Action::SelectPage(index) => select_page(index),
        Action::Toggle(field) => {
            let next = WINDOW.with(|slot| {
                let slot = slot.borrow();
                let state = slot.as_ref()?;
                if !field.is_enabled(&state.settings) {
                    return None;
                }
                Some(i32::from(field.get(&state.settings) == 0))
            });
            if let Some(next) = next {
                crate::app::change_settings(|settings| field.set(settings, next));
            }
        }
        Action::CardOption(field, option) => {
            crate::app::change_settings(|settings| field.set(settings, option as i32));
        }
        Action::ChoiceMenu(field) => {
            let Control::Choice(choices) = field.control() else { return };
            let snapshot = WINDOW.with(|slot| {
                let slot = slot.borrow();
                let state = slot.as_ref()?;
                let rect = anchor.or_else(|| state.focus_items.iter().find(|(_, a)| *a == action).map(|(r, _)| *r))?;
                Some((state.hwnd, state.scale, rect, field.get(&state.settings).max(0) as usize))
            });
            if let Some((hwnd, scale, rect, current)) = snapshot {
                let labels: Vec<String> = choices.iter().map(|t| pick(*t).to_string()).collect();
                if let Some(picked) = show_dropdown_menu(hwnd, scale, rect, &labels, current, action) {
                    crate::app::change_settings(|settings| field.set(settings, picked as i32));
                }
            }
        }
        Action::Slider(_) => {}
        Action::Button(field) => match field {
            Field::KeyMapping => open_key_map(),
            Field::IdentifyKeyboard => open_identify(false),
            Field::ShowTutorial => {
                let owner = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd));
                crate::onboarding::show_welcome(owner);
            }
            Field::ResetHints => {
                crate::app::change_settings(|settings| settings.seen_hints.clear());
                crate::onboarding::hints_were_reset();
            }
            _ => {}
        },
        Action::ForgetServer(row) => {
            let key = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|s| s.servers.get(row).map(|srv| (srv.host.clone(), srv.port))));
            if let Some((host, port)) = key {
                crate::app::forget_saved(&host, port);
            }
        }
        Action::McpCopyPath
        | Action::McpCopyCommand
        | Action::McpCopyJson
        | Action::McpOpen
        | Action::McpReveal
        | Action::McpCheck => mcp_clicked(&action),
        Action::McpCopyResult => {
            let data = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| (s.hwnd, s.mcp_result.clone())));
            if let Some((hwnd, text)) = data && !text.is_empty() {
                crate::clipboard::set_text(hwnd, &text);
            }
        }
        Action::KeyMapBack => {
            let keyboard = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|s| s.page_list.iter().position(|p| *p == Page::Keyboard)));
            if let Some(keyboard) = keyboard {
                select_page(keyboard);
            }
        }
        Action::KeyMapPlatform(platform) => {
            if KEY_MAP.with(|s| s.borrow().platform) == platform {
                return;
            }
            leave_key_map();
            KEY_MAP.with(|s| s.borrow_mut().platform = platform);
            request_key_map_rebuild();
        }
        Action::KeyMapRemove(row) => {
            let platform = KEY_MAP.with(|s| s.borrow().platform);
            let from = crate::key_remap::all().rules(platform).get(row).map(|r| r.from);
            if let Some(from) = from {
                crate::key_remap::update(|set| set.remove(platform, from));
                request_key_map_rebuild();
            }
        }
        Action::KeyMapAdd => begin_adding(),
        Action::KeyMapCancel => cancel_adding(),
        Action::KeyMapModifier(index) => {
            if let Some(&flag) = key_remap::MODIFIER_ORDER.get(index) {
                KEY_MAP.with(|state| {
                    if let Some(adding) = state.borrow_mut().adding.as_mut() {
                        adding.switched_on ^= flag;
                    }
                });
                if let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
                    invalidate(hwnd);
                }
            }
        }
        Action::KeyMapTargetMenu => {
            let snapshot = WINDOW.with(|slot| {
                let slot = slot.borrow();
                let state = slot.as_ref()?;
                let rect = anchor.or_else(|| state.focus_items.iter().find(|(_, a)| *a == action).map(|(r, _)| *r))?;
                Some((state.hwnd, state.scale, rect))
            });
            if let Some((hwnd, scale, rect)) = snapshot {
                let labels: Vec<String> = key_remap::target_choices().iter().map(|&c| key_remap::key_name(c)).collect();
                let current = KEY_MAP.with(|s| s.borrow().target_index);
                // The page is still waiting for the target key: keep the menu's keys out of it.
                crate::viewer::hook::set_capture_paused(true);
                let picked = show_dropdown_menu(hwnd, scale, rect, &labels, current, action);
                crate::viewer::hook::set_capture_paused(false);
                if let Some(picked) = picked {
                    KEY_MAP.with(|s| s.borrow_mut().target_index = picked);
                    invalidate(hwnd);
                }
            }
        }
        Action::KeyMapUseTarget => {
            let (from, target_index) = KEY_MAP.with(|state| {
                let s = state.borrow();
                (s.adding.as_ref().and_then(|a| a.from.map(|f| (f, a.switched_on))), s.target_index)
            });
            let target = key_remap::target_choices().get(target_index).copied();
            if let (Some((from, switched_on)), Some(target)) = (from, target) {
                add_rule(from, CapturedKey { key_code: target, modifiers: switched_on });
            }
        }
        Action::IdentifyAgain => {
            IDENTIFY.with(|state| {
                let mut s = state.borrow_mut();
                s.identification.reset();
                s.is_wrong = false;
            });
            begin_identifying();
            request_key_map_rebuild();
        }
        Action::IdentifyDone => {
            if let Some(result) = IDENTIFY.with(|s| s.borrow().found()) {
                keep_identification(result);
            }
            leave_identify_page();
        }
        Action::IdentifySkip => {
            keep_identification(KeyboardIdentificationResult::Skipped);
            leave_identify_page();
        }
        Action::IdentifyForget => {
            dm_win::log!("keyboard identification forgotten");
            // `change_settings` refreshes this window too.
            crate::app::change_settings(|settings| settings.forget_pc_keyboard_identification());
        }
        Action::PadEditProfile(_)
        | Action::PadNewProfile
        | Action::PadBack
        | Action::PadRename
        | Action::PadDuplicate
        | Action::PadDelete
        | Action::PadChooseControl(_)
        | Action::PadClearControl(_)
        | Action::PadPickerCancel
        | Action::PadKindMenu
        | Action::PadPickerModifier(_)
        | Action::PadPickerChoice
        | Action::PadEnterText
        | Action::PadPickerTitle
        | Action::PadPickerUse => gamepad_page::act(action, anchor),
        Action::CheckForUpdates => updater::check_now(),
        Action::ToggleAutomaticUpdateChecks => {
            updater::set_checks_automatically(!updater::checks_automatically());
            if let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|state| state.hwnd)) {
                invalidate(hwnd);
            }
        }
        Action::CopySystemInfo => {
            let snap = WINDOW.with(|slot| {
                slot.borrow().as_ref().map(|s| {
                    let header = format!("DeskMelt {} (Protocol {})", env!("CARGO_PKG_VERSION"), dm_protocol::PROTOCOL_VERSION);
                    let rows: Vec<(String, String)> = client_system_info_rows(&s.os_text, s.tailscale_status.as_ref())
                        .into_iter()
                        .map(|(l, v, _)| (l, v))
                        .collect();
                    (s.hwnd, dm_core::system_info::format_plain_text(&header, &rows))
                })
            });
            if let Some((hwnd, text_to_copy)) = snap
                && dm_win::clipboard::set_text(hwnd, &text_to_copy)
            {
                WINDOW.with(|slot| {
                    if let Some(s) = slot.borrow_mut().as_mut() {
                        s.sysinfo_copied = true;
                    }
                });
                unsafe {
                    SetTimer(Some(hwnd), SYSINFO_COPIED_TIMER, 1500, None);
                }
                invalidate(hwnd);
            }
        }
    }
}

// MARK: Keyboard navigation

fn handle_key(hwnd: HWND, key: u16, shift: bool, is_repeat: bool) -> bool {
    if key == VK_TAB.0 {
        let moved = WINDOW.with(|slot| {
            let mut slot = slot.borrow_mut();
            let state = slot.as_mut()?;
            if state.focus_items.is_empty() {
                return None;
            }
            let current = state.focus.as_ref().and_then(|f| state.focus_items.iter().position(|(_, a)| a == f));
            let next_idx = match current {
                Some(i) if shift => (i + state.focus_items.len() - 1) % state.focus_items.len(),
                Some(i) => (i + 1) % state.focus_items.len(),
                None if shift => state.focus_items.len() - 1,
                None => 0,
            };
            let (rect, action) = state.focus_items[next_idx].clone();
            state.focus = Some(action.clone());
            state.shows_keyboard_focus = true;
            Some((rect, action))
        });
        if let Some((rect, action)) = moved {
            if !action.is_sidebar() {
                reveal_rect(rect);
            }
            invalidate(hwnd);
        }
        return true;
    }

    let focused = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|s| s.focus.clone()));

    // Focused slider: Left/Right by step, PageUp/PageDown by 2*step, Home/End to bounds.
    if let Some(Action::Slider(field)) = focused
        && let Control::Percent { min, max, step } = field.control()
    {
        let current = WINDOW.with(|slot| slot.borrow().as_ref().map_or(min, |s| field.get(&s.settings)));
        let next = match key {
            k if k == VK_LEFT.0 => Some((current - step).clamp(min, max)),
            k if k == VK_RIGHT.0 => Some((current + step).clamp(min, max)),
            k if k == VK_PRIOR.0 => Some((current + step * 2).clamp(min, max)),
            k if k == VK_NEXT.0 => Some((current - step * 2).clamp(min, max)),
            k if k == VK_HOME.0 => Some(min),
            k if k == VK_END.0 => Some(max),
            _ => None,
        };
        if let Some(val) = next {
            crate::app::change_settings(|settings| field.set(settings, val));
            return true;
        }
    }

    // Sidebar focused: Up/Down moves between pages directly.
    if let Some(Action::SelectPage(index)) = focused {
        let count = WINDOW.with(|slot| slot.borrow().as_ref().map_or(0, |s| s.page_list.len()));
        if count > 0 {
            let next = match key {
                k if k == VK_UP.0 => Some(index.saturating_sub(1)),
                k if k == VK_DOWN.0 => Some((index + 1).min(count - 1)),
                k if k == VK_HOME.0 => Some(0),
                k if k == VK_END.0 => Some(count - 1),
                _ => None,
            };
            if let Some(next_page) = next {
                WINDOW.with(|slot| {
                    if let Some(state) = slot.borrow_mut().as_mut() {
                        state.focus = Some(Action::SelectPage(next_page));
                        state.shows_keyboard_focus = true;
                    }
                });
                select_page(next_page);
                return true;
            }
        }
    }

    // Card option focused: Left/Right moves within the same field's cards.
    if let Some(Action::CardOption(field, option)) = focused
        && let Control::Choice(choices) = field.control()
    {
        let next = match key {
            k if k == VK_LEFT.0 => Some(option.saturating_sub(1)),
            k if k == VK_RIGHT.0 => Some((option + 1).min(choices.len().saturating_sub(1))),
            _ => None,
        };
        if let Some(opt) = next {
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.focus = Some(Action::CardOption(field, opt));
                    state.shows_keyboard_focus = true;
                }
            });
            crate::app::change_settings(|settings| field.set(settings, opt as i32));
            return true;
        }
    }

    // Activate focused control on Space or Enter (not on auto-repeat).
    if key == VK_SPACE.0 || key == VK_RETURN.0 {
        if is_repeat {
            return true;
        }
        if let Some(action) = focused {
            let find_rect = |action: &Action| {
                WINDOW.with(|slot| {
                    slot.borrow().as_ref().and_then(|s| s.focus_items.iter().find(|(_, a)| a == action).map(|(r, _)| *r))
                })
            };
            // A focus the current page no longer draws (disabled, or left from another page) does nothing.
            let Some(rect) = find_rect(&action) else { return true };
            let rect = if action.is_sidebar() {
                rect
            } else {
                // Scroll the item into view and paint, so a drop-down opens at its new place.
                reveal_rect(rect);
                if let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
                    unsafe {
                        let _ = UpdateWindow(hwnd);
                    }
                }
                find_rect(&action).unwrap_or(rect)
            };
            act(action, Some(rect));
            return true;
        }
    }

    // Page scrolling keys when no focused control consumed them.
    match key {
        k if k == VK_PRIOR.0 => {
            let page = WINDOW.with(|slot| slot.borrow().as_ref().map_or(200.0, |s| client_height_dip(s.hwnd, s.scale) * 0.85));
            scroll_by(-page);
            true
        }
        k if k == VK_NEXT.0 => {
            let page = WINDOW.with(|slot| slot.borrow().as_ref().map_or(200.0, |s| client_height_dip(s.hwnd, s.scale) * 0.85));
            scroll_by(page);
            true
        }
        k if k == VK_UP.0 => {
            scroll_by(-WHEEL_STEP);
            true
        }
        k if k == VK_DOWN.0 => {
            scroll_by(WHEEL_STEP);
            true
        }
        _ => false,
    }
}

// MARK: Key Mapping & Identify Keyboard logic

fn request_key_map_rebuild() {
    let hwnd = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd));
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_REBUILD_KEY_MAP, WPARAM(0), LPARAM(0));
        }
    }
}

fn open_key_map() {
    leave_key_map();
    EXTRA.with(|extra| extra.set(ExtraPage::KeyMap));
    let index = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.page_list.len()));
    if let Some(index) = index {
        select_page(index);
    }
}

fn leave_key_map() {
    crate::viewer::hook::stop_capture();
    if let Some(window) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
        unsafe {
            let _ = KillTimer(Some(window), CAPTURE_TIMER);
        }
    }
    KEY_MAP.with(|state| state.borrow_mut().adding = None);
    IDENTIFY.with(|state| state.borrow_mut().is_waiting = false);
}

fn cancel_adding() {
    leave_key_map();
    request_key_map_rebuild();
}

fn begin_adding() {
    let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) else { return };
    let platform = KEY_MAP.with(|state| {
        let mut s = state.borrow_mut();
        s.adding = Some(Adding { from: None, switched_on: 0, message: None });
        s.target_index = 0;
        s.platform
    });
    let settings = crate::app::current_settings().unwrap_or_default();
    let mut capture = KeyCapture::new(platform, settings.mac_modifier_mapping, crate::app::pc_layout().is_jis);
    capture.set_detects_japanese_keyboard(settings.keyboard_layout == KeyboardLayout::Automatic);
    crate::viewer::hook::start_capture(hwnd, capture);
    unsafe {
        SetTimer(Some(hwnd), CAPTURE_TIMER, CAPTURE_TIMEOUT_MS, None);
    }
    request_key_map_rebuild();
}

fn key_captured(key: usize, modifiers: u64) {
    if EXTRA.with(Cell::get) == ExtraPage::Identify {
        identify_key_captured(key);
        return;
    }
    let step = KEY_MAP.with(|state| state.borrow().adding.as_ref().map(|a| (a.from, a.switched_on)));
    let Some((from, switched_on)) = step else { return };
    let set_message = |message: Option<Text>| {
        KEY_MAP.with(|state| {
            if let Some(adding) = state.borrow_mut().adding.as_mut() {
                adding.message = message;
            }
        });
    };
    set_message(None);
    if key == crate::viewer::hook::CAPTURED_UNMAPPABLE {
        set_message(Some(settings_form::KEY_CANNOT_BE_MAPPED));
        request_key_map_rebuild();
        return;
    }
    let code = key as u16;
    match from {
        None if key_remap::is_remappable(code) => {
            KEY_MAP.with(|state| {
                if let Some(adding) = state.borrow_mut().adding.as_mut() {
                    adding.from = Some(code);
                }
            });
            request_key_map_rebuild();
        }
        None => {
            set_message(Some(settings_form::KEY_CANNOT_BE_MAPPED));
            request_key_map_rebuild();
        }
        Some(from) => add_rule(from, CapturedKey { key_code: code, modifiers: modifiers | switched_on }),
    }
}

fn add_rule(from: u16, to: CapturedKey) {
    let platform = KEY_MAP.with(|state| state.borrow().platform);
    let rule = KeyRemapRule { from, to: KeyChord { key_code: to.key_code, modifiers: to.modifiers } };
    if crate::key_remap::update(|set| set.add(platform, rule)) {
        leave_key_map();
    } else {
        let message = if key_remap::is_remappable(to.key_code) {
            settings_form::KEY_CANNOT_BE_ITSELF
        } else {
            settings_form::KEY_CANNOT_BE_MAPPED
        };
        KEY_MAP.with(|state| {
            if let Some(adding) = state.borrow_mut().adding.as_mut() {
                adding.message = Some(message);
            }
        });
    }
    request_key_map_rebuild();
}

fn open_identify(is_automatic: bool) {
    leave_key_map();
    EXTRA.with(|extra| extra.set(ExtraPage::Identify));
    IDENTIFY.with(|state| {
        let mut s = state.borrow_mut();
        *s = IdentifyState::new();
        s.is_automatic = is_automatic;
    });
    begin_identifying();
    let index = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.page_list.len()));
    if let Some(index) = index {
        select_page(index);
    }
}

fn begin_identifying() {
    let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) else { return };
    let settings = crate::app::current_settings().unwrap_or_default();
    let mut capture = KeyCapture::new(dm_protocol::ServerPlatform::MacOs, settings.mac_modifier_mapping, crate::app::pc_layout().is_jis);
    capture.set_detects_japanese_keyboard(false);
    crate::viewer::hook::start_capture(hwnd, capture);
    unsafe {
        SetTimer(Some(hwnd), CAPTURE_TIMER, CAPTURE_TIMEOUT_MS, None);
    }
    IDENTIFY.with(|state| state.borrow_mut().is_waiting = true);
}

fn identify_key_captured(key: usize) {
    let outcome = if key == crate::viewer::hook::CAPTURED_UNMAPPABLE {
        IdentifyOutcome::WrongKey
    } else {
        IDENTIFY.with(|state| state.borrow_mut().identification.press(key as u16))
    };
    let is_found = IDENTIFY.with(|state| {
        let mut s = state.borrow_mut();
        match outcome {
            IdentifyOutcome::Next | IdentifyOutcome::Identified(_) => s.is_wrong = false,
            IdentifyOutcome::WrongKey => s.is_wrong = true,
            IdentifyOutcome::Ignored => {}
        }
        s.found().is_some()
    });
    if is_found {
        leave_key_map();
    }
    request_key_map_rebuild();
}

fn keep_identification(result: KeyboardIdentificationResult) {
    dm_win::log!("keyboard identification kept: {result:?}");
    if result != KeyboardIdentificationResult::Skipped {
        keys::forget_japanese_keyboard_seen();
    }
    crate::app::change_settings(|settings| settings.set_pc_keyboard_identification(result));
}

fn leave_identify_page() {
    let keyboard = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|s| s.page_list.iter().position(|p| *p == Page::Keyboard)));
    if let Some(keyboard) = keyboard {
        select_page(keyboard);
    }
    if let Some(settings) = crate::app::current_settings() {
        refresh(&settings);
    }
}

// MARK: MCP worker

fn mcp_helper() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join(mcp_setup::FILE_NAME);
    path.is_file().then_some(path)
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn run_mcp_program(helper: &Path, arguments: &[&str], timeout: Duration, language: Language) -> Result<(bool, String), String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    let mut child = Command::new(helper)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| error.to_string())?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = drain(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(mcp_setup::timed_out(language, timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(error) => return Err(error.to_string()),
        }
    };
    let text = [stdout, stderr]
        .map(|reader| String::from_utf8_lossy(&reader.join().unwrap_or_default()).trim().to_string())
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Ok((status.success(), text))
}

fn prepare_mcp_configuration(helper: &Path, language: Language) -> Result<PathBuf, String> {
    let timeout = Duration::from_secs(mcp_setup::COMMAND_TIMEOUT_SECONDS);
    let (created, text) = run_mcp_program(helper, &["--init-config"], timeout, language)?;
    if !created {
        return Err(text);
    }
    let (found, text) = run_mcp_program(helper, &["--print-config-path"], timeout, language)?;
    if !found {
        return Err(text);
    }
    Ok(PathBuf::from(text.trim()))
}

#[derive(Clone, Copy)]
enum McpJob {
    Open,
    Reveal,
    Check,
}

fn set_mcp_result(text: &str, is_error: bool) {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.mcp_result = text.to_string();
        state.mcp_is_error = is_error;
        Some(state.hwnd)
    });
    if let Some(hwnd) = hwnd {
        invalidate(hwnd);
    }
}

fn run_mcp_job(helper: PathBuf, job: McpJob) {
    let window = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        if state.mcp_is_busy {
            return None;
        }
        state.mcp_is_busy = true;
        state.mcp_result = if matches!(job, McpJob::Check) { pick(mcp_setup::CHECKING).to_string() } else { String::new() };
        state.mcp_is_error = false;
        Some(state.hwnd)
    });
    let Some(hwnd) = window else { return };
    invalidate(hwnd);
    let target = hwnd.0 as isize;
    let language = crate::add_server::language();
    std::thread::spawn(move || {
        let outcome = match job {
            McpJob::Check => {
                let timeout = Duration::from_secs(mcp_setup::CHECK_TIMEOUT_SECONDS);
                match run_mcp_program(&helper, &["--check"], timeout, language) {
                    Ok((is_ok, text)) => McpOutcome::Text(text, !is_ok),
                    Err(error) => McpOutcome::Text(mcp_setup::failed(language, &error), true),
                }
            }
            McpJob::Open | McpJob::Reveal => match prepare_mcp_configuration(&helper, language) {
                Ok(path) if matches!(job, McpJob::Open) => McpOutcome::Open(path),
                Ok(path) => McpOutcome::Reveal(path),
                Err(error) => McpOutcome::Text(mcp_setup::failed(language, &error), true),
            },
        };
        if let Ok(mut outcomes) = MCP_OUTCOMES.lock() {
            outcomes.push((target, outcome));
        }
        unsafe {
            let _ = PostMessageW(Some(HWND(target as *mut _)), WM_MCP_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

fn mcp_job_done() {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.mcp_is_busy = false;
        Some(state.hwnd)
    });
    let outcomes = MCP_OUTCOMES.lock().map(|mut o| std::mem::take(&mut *o)).unwrap_or_default();
    let current = hwnd.map(|hwnd| hwnd.0 as isize);
    for (_, outcome) in outcomes.into_iter().filter(|(target, _)| Some(*target) == current) {
        match outcome {
            McpOutcome::Text(text, is_error) => set_mcp_result(&text, is_error),
            McpOutcome::Open(path) => open_configuration(&path),
            McpOutcome::Reveal(path) => reveal_in_explorer(&path),
        }
    }
    if let Some(hwnd) = hwnd {
        invalidate(hwnd);
    }
}

fn open_configuration(path: &Path) {
    let file = HSTRING::from(path.as_os_str());
    let result = unsafe { ShellExecuteW(None, w!("edit"), PCWSTR(file.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if (result.0 as isize) <= 32 {
        let argument = HSTRING::from(format!("\"{}\"", path.display()));
        unsafe {
            ShellExecuteW(None, w!("open"), w!("notepad.exe"), PCWSTR(argument.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
}

fn reveal_in_explorer(path: &Path) {
    let argument = HSTRING::from(format!("/select,\"{}\"", path.display()));
    unsafe {
        ShellExecuteW(None, w!("open"), w!("explorer.exe"), PCWSTR(argument.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn mcp_clicked(action: &Action) {
    let Some(helper) = mcp_helper() else { return };
    let path = helper.display().to_string();
    let window = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)).unwrap_or_default();
    match action {
        Action::McpCopyPath => crate::clipboard::set_text(window, &path),
        Action::McpCopyCommand => crate::clipboard::set_text(window, &mcp_setup::claude_code_command(&path)),
        Action::McpCopyJson => crate::clipboard::set_text(window, &mcp_setup::claude_desktop_json(&path)),
        Action::McpOpen => run_mcp_job(helper, McpJob::Open),
        Action::McpReveal => run_mcp_job(helper, McpJob::Reveal),
        Action::McpCheck => run_mcp_job(helper, McpJob::Check),
        _ => {}
    }
}

// MARK: Closing & window procedure

fn close() {
    let is_asking = EXTRA.with(Cell::get) == ExtraPage::Identify
        && IDENTIFY.with(|state| state.borrow().is_automatic)
        && WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|s| s.page == s.page_list.len()))
        && crate::app::current_settings().is_some_and(|settings| settings.pc_keyboard_identification().is_none());
    if is_asking {
        keep_identification(KeyboardIdentificationResult::Skipped);
    }
    if let Some(window) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
        unsafe {
            let _ = DestroyWindow(window);
        }
    }
}

fn point(lparam: LPARAM, scale: f32) -> (f32, f32) {
    (f32::from(lparam.0 as i16) / scale, f32::from((lparam.0 >> 16) as i16) / scale)
}

fn current_scale() -> f32 {
    WINDOW.with(|slot| slot.borrow().as_ref().map_or(1.0, |s| s.scale))
}

fn hit_at(x: f32, y: f32) -> Option<(usize, Rect, Action)> {
    WINDOW.with(|slot| {
        let slot = slot.borrow();
        let state = slot.as_ref()?;
        state.hits.iter().enumerate().rev().find(|(_, (r, _))| r.contains(x, y)).map(|(i, (r, a))| (i, *r, a.clone()))
    })
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_DPICHANGED => {
            let suggested = unsafe { (lparam.0 as *const RECT).as_ref() }.copied();
            apply_dpi(window, (wparam.0 & 0xFFFF) as u32, suggested);
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_DWMCOMPOSITIONCHANGED => {
            queue_appearance(window);
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_REFRESH_APPEARANCE => {
            apply_appearance();
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(window, &mut ps) };
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    paint(state);
                }
            });
            let _ = unsafe { EndPaint(window, &ps) };
            LRESULT(0)
        }
        WM_SIZE => {
            let (w, h) = ((lparam.0 & 0xFFFF) as u32, ((lparam.0 >> 16) & 0xFFFF) as u32);
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut()
                    && w > 0
                    && h > 0
                {
                    if let Some(target) = &state.target {
                        let _ = unsafe { target.Resize(&D2D_SIZE_U { width: w, height: h }) };
                    }
                    if state.content_height > 0.0 {
                        let height_dip = h as f32 / state.scale;
                        state.scroll = state.scroll.clamp(0.0, (state.content_height - height_dip).max(0.0));
                    }
                }
            });
            invalidate(window);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let hit = unsafe { DefWindowProcW(window, message, wparam, lparam) };
            let hit = match hit.0 as u32 {
                HTLEFT | HTRIGHT => HTBORDER,
                HTTOPLEFT | HTTOPRIGHT => HTTOP,
                HTBOTTOMLEFT | HTBOTTOMRIGHT => HTBOTTOM,
                other => other,
            };
            LRESULT(hit as isize)
        }
        WM_GETMINMAXINFO => {
            if let Some((width, height)) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.min_size)) {
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize.x = width;
                info.ptMaxTrackSize.x = width;
                info.ptMinTrackSize.y = height;
            }
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.has_keyboard_focus = message == WM_SETFOCUS;
                }
            });
            invalidate(window);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(lparam, current_scale());
            drag_slider_to(x);
            drag_scrollbar_to(y);
            let hover = hit_at(x, y).map(|(index, _, _)| index);
            let (changed, must_track) = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let Some(state) = slot.as_mut() else { return (false, false) };
                let prev_over_bar = state.pointer.zip(state.scrollbar_track).is_some_and(|((px, py), r)| r.contains(px, py));
                let now_over_bar = state.scrollbar_track.is_some_and(|r| r.contains(x, y));
                let changed = state.hover != hover || prev_over_bar != now_over_bar;
                state.hover = hover;
                state.pointer = Some((x, y));
                let must_track = !std::mem::replace(&mut state.is_tracking_pointer, true);
                (changed, must_track)
            });
            if must_track {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut track);
                }
            }
            if changed {
                invalidate(window);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.pointer = None;
                    state.hover = None;
                    state.is_tracking_pointer = false;
                }
            });
            invalidate(window);
            LRESULT(0)
        }
        WM_SETCURSOR if HWND(wparam.0 as *mut _) == window && (lparam.0 & 0xFFFF) == 1 => {
            let mut at = POINT::default();
            let interactive = unsafe { GetCursorPos(&mut at) }.is_ok() && {
                unsafe {
                    let _ = ScreenToClient(window, &mut at);
                }
                let s = current_scale();
                let (x, y) = (at.x as f32 / s, at.y as f32 / s);
                hit_at(x, y).is_some()
                    || WINDOW.with(|slot| slot.borrow().as_ref().and_then(|st| st.scrollbar_track).is_some_and(|r| r.contains(x, y)))
            };
            unsafe {
                let _ = SetCursor(LoadCursorW(None, if interactive { IDC_HAND } else { IDC_ARROW }).ok());
            }
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point(lparam, current_scale());
            if begin_scrollbar_drag(window, x, y) {
                return LRESULT(0);
            }
            if let Some((field, val)) = begin_slider_drag(window, x, y) {
                crate::app::preview_settings(|settings| field.set(settings, val));
                return LRESULT(0);
            }
            let hit = hit_at(x, y);
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.shows_keyboard_focus = false;
                    state.focus = hit.as_ref().map(|(_, _, a)| a.clone());
                }
            });
            unsafe {
                let _ = SetFocus(Some(window));
            }
            invalidate(window);
            if let Some((_, rect, action)) = hit {
                act(action, Some(rect));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            end_slider_drag(true);
            end_scrollbar_drag(true);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            end_slider_drag(false);
            end_scrollbar_drag(false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = f32::from((wparam.0 >> 16) as i16) / 120.0;
            scroll_by(-delta * WHEEL_STEP);
            LRESULT(0)
        }
        WM_MEASUREITEM => {
            if unsafe { crate::menu_theme::measure(&mut *(lparam.0 as *mut MEASUREITEMSTRUCT)) } {
                LRESULT(1)
            } else {
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
        WM_DRAWITEM => {
            if unsafe { crate::menu_theme::draw(&*(lparam.0 as *const DRAWITEMSTRUCT)) } {
                LRESULT(1)
            } else {
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
        WM_REBUILD_SERVERS => {
            let servers = crate::app::saved_servers();
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.servers = servers;
                }
            });
            invalidate(window);
            LRESULT(0)
        }
        WM_REBUILD_KEY_MAP => {
            invalidate(window);
            LRESULT(0)
        }
        crate::viewer::hook::WM_KEY_CAPTURED => {
            key_captured(wparam.0, lparam.0 as u64);
            LRESULT(0)
        }
        crate::viewer::hook::WM_KEY_CAPTURE_LOST => {
            cancel_adding();
            LRESULT(0)
        }
        WM_MCP_DONE => {
            mcp_job_done();
            LRESULT(0)
        }
        WM_SYSTEM_PROBE => {
            if let Some(status) = TAILSCALE_PROBE_RESULT.lock().unwrap().take() {
                WINDOW.with(|slot| {
                    if let Some(state) = slot.borrow_mut().as_mut() {
                        state.tailscale_status = Some(status);
                        state.tailscale_probing = false;
                    }
                });
                invalidate(window);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == CAPTURE_TIMER => {
            cancel_adding();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PAD_TIMER => {
            let page = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|state| state.page_list.get(state.page).copied()));
            let is_stale = match page {
                Some(Page::GameController) => {
                    let pads = crate::gamepad::connected_slots();
                    SHOWN_PADS.with(|shown| shown.replace(pads.clone())) != pads
                }
                Some(Page::Updates) => {
                    let last_check = updater::last_check();
                    WINDOW.with(|slot| {
                        slot.borrow_mut().as_mut().is_some_and(|state| std::mem::replace(&mut state.last_update_check, last_check) != last_check)
                    })
                }
                _ => false,
            };
            if is_stale {
                invalidate(window);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SYSINFO_COPIED_TIMER => {
            unsafe {
                let _ = KillTimer(Some(window), SYSINFO_COPIED_TIMER);
            }
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.sysinfo_copied = false;
                }
            });
            invalidate(window);
            LRESULT(0)
        }
        WM_CLOSE => {
            close();
            LRESULT(0)
        }
        WM_DESTROY => {
            crate::viewer::hook::stop_capture();
            unsafe {
                let _ = KillTimer(Some(window), CAPTURE_TIMER);
                let _ = KillTimer(Some(window), SYSINFO_COPIED_TIMER);
                let _ = KillTimer(Some(window), PAD_TIMER);
            }
            WINDOW.with(|slot| {
                let _ = slot.borrow_mut().take();
            });
            if let Ok(mut outcomes) = MCP_OUTCOMES.lock() {
                outcomes.clear();
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
