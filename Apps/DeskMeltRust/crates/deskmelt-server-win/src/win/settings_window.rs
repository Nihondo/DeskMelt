//! Direct2D + DirectWrite settings window for DeskMelt Server for Windows, matching both the
//! Mac server's grouped pages (`ServerSettingsView.swift`) and the Windows client's
//! Direct2D settings window (`deskmelt-client-win/src/settings_window.rs`).
//!
//! Only the two free-text fields (server Name and Port) use borderless native `EDIT` children
//! embedded inside Direct2D pills so IME input works seamlessly; every other control, card,
//! diagram and scrollbar is rendered in a single GPU-composited frame, and drop-downs open
//! `MenuTheme`-themed native popup menus.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use dm_protocol::VideoCodec;
use dm_win::updater;
use windows::Graphics::Capture::GraphicsCaptureSession;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory1,
    ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, ClientToScreen, CreateFontW, CreateSolidBrush, DC_BRUSH, DEFAULT_CHARSET, DEFAULT_PITCH,
    DeleteObject, EndPaint, FF_DONTCARE, FW_NORMAL, GetMonitorInfoW, GetStockObject, GetSysColor, HBRUSH, HDC, HFONT,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, UpdateWindow, MONITORINFO, MonitorFromWindow, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    ScreenToClient, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_SETLIMITTEXT, MEASUREITEMSTRUCT, SetWindowTheme, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Input::Ime::{GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN,
    VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::settings_d2d::{
    self, COMMAND_PICTURE_HEIGHT, Canvas, Formats as D2dFormats, MenuTheme, Rect, SystemColors, TAILSCALE_HEIGHT,
    TAILSCALE_WIDTH, appearance_palette, bitmap_from_hicon, color_to_colorref, draw_menu, high_contrast, measure_menu,
    measure_wrapped_height, with_alpha,
};
use super::elevated_control::{self, Control};
use super::{notifications, pairing_qr, pairing_short_code, startup, tray, vigem};
use crate::config::CommandKey;
use crate::encoding::CodecChoice;
use crate::localization::text;
use crate::server::Server;
use crate::settings_form::{InvalidField, SettingsForm, save_settings};
use crate::win::known_folder;

// Layout constants in DIPs (identical to `deskmelt-client-win/src/settings_window.rs`).
const SIDEBAR: f32 = 196.0;
const MARGIN: f32 = 16.0;
const CONTENT_WIDTH: f32 = 470.0;
const SECTION_PAD_X: f32 = 14.0;
const SECTION_INNER_WIDTH: f32 = CONTENT_WIDTH - SECTION_PAD_X * 2.0;
const SECTION_ROW_PAD_Y: f32 = 10.0;
const SECTION_GAP: f32 = 14.0;
const SCROLLBAR_GUTTER: f32 = 14.0;
const CLIENT_WIDTH: f32 = SIDEBAR + MARGIN + CONTENT_WIDTH + MARGIN + SCROLLBAR_GUTTER;
const MIN_CLIENT_HEIGHT: f32 = 300.0;
const PAGE_ROW_HEIGHT: f32 = 36.0;
const CONTROL_HEIGHT: f32 = 28.0;
const WHEEL_STEP: f32 = 52.0;

const ID_NAME_EDIT: usize = 110;
const ID_PORT_EDIT: usize = 140;
const STATUS_TIMER: usize = 1;
const COPIED_TIMER: usize = 2;
const SYSINFO_COPIED_TIMER: usize = 3;
const WM_REFRESH_APPEARANCE: u32 = WM_APP + 6;
const WM_SYSTEM_PROBE: u32 = WM_APP + 7;
const WM_NOTIFICATION_ACCESS: u32 = WM_APP + 8;
const WM_ELEVATED_CONTROL: u32 = WM_APP + 9;
const EM_SETCUEBANNER: u32 = 0x1501;
const ABOUT_ICON_SIZE: f32 = 64.0;
const ABOUT_TOP_MARGIN: f32 = 16.0;

// (localization key, Segoe MDL2 Assets glyph) — matching Mac ServerSettingsView.
const PAGES: &[(&str, &str)] = &[
    ("settings.general", "\u{E713}"),
    ("settings.security", "\u{E72E}"),
    ("settings.video", "\u{E714}"),
    ("settings.network", "\u{E774}"),
    ("settings.permissions", "\u{E8D7}"),
    ("settings.updates", "\u{E895}"),
    ("settings.about", "\u{E946}"),
];
const UPDATES_PAGE: usize = 5;
const ABOUT_PAGE: usize = 6;

/// The pages the sidebar shows, as indices of `PAGES`. Only an installed copy updates itself.
fn visible_pages() -> Vec<usize> {
    (0..PAGES.len()).filter(|page| *page != UPDATES_PAGE || updater::is_available()).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    SelectPage(usize),
    EditName,
    ToggleStartup,
    ToggleKeepUnlocked,
    CommandKeyMenu,
    CopyCode,
    ShowQr,
    PairWithCode,
    NewCode,
    ToggleAllowUsers,
    ToggleAllowFiles,
    ChooseFolder,
    UseDownloads,
    ToggleForwardNotifications,
    CodecMenu,
    FrameRateMenu,
    EditPort,
    OpenSettingsFolder,
    RequestNotificationAccess,
    OpenNotificationSettings,
    ToggleElevatedControl,
    OpenFirewall,
    CopySystemInfo,
    CheckForUpdates,
    ToggleAutomaticUpdateChecks,
}

impl Action {
    fn is_sidebar(&self) -> bool {
        matches!(self, Action::SelectPage(_))
    }
}

struct State {
    server: Arc<Server>,
    hwnd: HWND,
    name_edit: HWND,
    port_edit: HWND,
    edit_font: HFONT,
    name_edit_bounds: Option<(i32, i32, i32, i32)>,
    port_edit_bounds: Option<(i32, i32, i32, i32)>,
    scale: f32,
    dark: bool,
    contrast: Option<SystemColors>,
    appearance_pending: bool,
    factory: ID2D1Factory1,
    write: IDWriteFactory,
    wic: Option<IWICImagingFactory>,
    target: Option<ID2D1HwndRenderTarget>,
    about_bitmap: Option<ID2D1Bitmap>,
    formats: D2dFormats,
    page: usize,
    scroll: f32,
    content_height: f32,
    min_size: (i32, i32),
    max_height: i32,
    // Form state mirrored locally so painting never blocks on server locks.
    startup_enabled: bool,
    startup_available: bool,
    keeps_screen_unlocked: bool,
    command_key: CommandKey,
    pairing_code: String,
    copied_recently: bool,
    allows_other_users: bool,
    allows_file_transfer: bool,
    file_save_folder: String,
    forwards_notifications: bool,
    codec: CodecChoice,
    max_frame_rate: i64,
    status_text: String,
    network_note_text: String,
    capture_supported: bool,
    notification_access: Option<notifications::Access>,
    is_elevated: Option<bool>,
    elevated_control: Option<Control>,
    is_changing_elevated_control: bool,
    os_text: String,
    vigem_installed: Option<bool>,
    tailscale_status: Option<dm_win::tailscale::ProbeStatus>,
    probe_in_flight: bool,
    sysinfo_copied: bool,
    last_update_check: Option<u64>,
    saving: bool,
    // Interactive layout state collected during paint.
    hits: Vec<(Rect, Action)>,
    focus_items: Vec<(Rect, Action)>,
    hover: Option<usize>,
    pointer: Option<(f32, f32)>,
    is_tracking_pointer: bool,
    focus: Option<Action>,
    shows_keyboard_focus: bool,
    has_keyboard_focus: bool,
    open_combo: Option<Action>,
    dragging_scrollbar: Option<(f32, f32)>,
    scrollbar_track: Option<Rect>,
    scrollbar_thumb: Option<Rect>,
}

thread_local! {
    static WINDOW: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct SystemProbeResult {
    vigem_installed: bool,
    tailscale: dm_win::tailscale::ProbeStatus,
}

static PROBE_RESULT: Mutex<Option<SystemProbeResult>> = Mutex::new(None);
static NOTIFICATION_RESULT: Mutex<Option<notifications::Access>> = Mutex::new(None);

fn spawn_system_probe(hwnd: HWND) {
    let should_start = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(state) = slot.as_mut() else { return false };
        if state.probe_in_flight {
            return false;
        }
        state.probe_in_flight = true;
        true
    });
    if !should_start {
        return;
    }
    let raw_hwnd = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("settings-system-probe".into()).spawn(move || {
        let vigem_installed = vigem::is_available();
        let tailscale = dm_win::tailscale::probe_status();
        *PROBE_RESULT.lock().unwrap() = Some(SystemProbeResult { vigem_installed, tailscale });
        unsafe {
            let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_SYSTEM_PROBE, WPARAM(0), LPARAM(0));
        }
    });
}

fn spawn_notification_access_request(hwnd: HWND) {
    let raw_hwnd = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("notification-access".into()).spawn(move || {
        let access = notifications::request_access().ok().or_else(|| notifications::access_status().ok());
        if let Some(access) = access {
            *NOTIFICATION_RESULT.lock().unwrap() = Some(access);
            unsafe {
                let _ = PostMessageW(Some(HWND(raw_hwnd as *mut _)), WM_NOTIFICATION_ACCESS, WPARAM(0), LPARAM(0));
            }
        }
    });
}

fn invalidate(window: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(window), None, false);
    }
}

fn window_style() -> WINDOW_STYLE {
    WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN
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
        let _ = AdjustWindowRectExForDpi(&mut frame, window_style(), false, WS_EX_APPWINDOW, dpi);
    }
    (frame.right - frame.left, frame.bottom - frame.top)
}

fn make_edit_font(scale: f32) -> HFONT {
    unsafe {
        CreateFontW(
            -(14.0 * scale).round() as i32,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            w!("Segoe UI"),
        )
    }
}

// MARK: Public API (preserving compatibility with tray.rs, tray_panel.rs, pairing_qr.rs)

pub fn open(server: Arc<Server>) -> Result<()> {
    if let Some(window) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
        unsafe {
            let _ = ShowWindow(window, SW_RESTORE);
            let _ = SetForegroundWindow(window);
        }
        return Ok(());
    }
    create(server)
}

/// Route keyboard navigation through the tray's message loop while preserving IME input in EDIT fields.
pub fn translate_message(message: &MSG) -> bool {
    let handles = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| (s.hwnd, s.name_edit, s.port_edit)));
    let Some((hwnd, name_edit, port_edit)) = handles else { return false };
    if message.hwnd != hwnd && message.hwnd != name_edit && message.hwnd != port_edit {
        return false;
    }
    if message.message == WM_LBUTTONDOWN && (message.hwnd == name_edit || message.hwnd == port_edit) {
        let action = if message.hwnd == name_edit { Action::EditName } else { Action::EditPort };
        WINDOW.with(|slot| {
            if let Some(state) = slot.borrow_mut().as_mut() {
                state.shows_keyboard_focus = false;
                state.focus = Some(action);
            }
        });
        invalidate(hwnd);
        return false;
    }
    if message.message != WM_KEYDOWN || unsafe { GetFocus() } != message.hwnd {
        return false;
    }
    let held = |vk: i32| unsafe { GetKeyState(vk) } < 0;
    if held(VK_CONTROL.0 as i32) || held(VK_MENU.0 as i32) {
        return false;
    }
    let key = message.wParam.0 as u16;
    let shift = held(VK_SHIFT.0 as i32);

    if key == VK_ESCAPE.0 {
        if (message.hwnd == name_edit || message.hwnd == port_edit) && is_ime_composing(message.hwnd) {
            return false;
        }
        close_window();
        return true;
    }

    if key == VK_TAB.0 {
        if (message.hwnd == name_edit || message.hwnd == port_edit) && is_ime_composing(message.hwnd) {
            return false;
        }
        if message.hwnd == name_edit || message.hwnd == port_edit {
            let action = if message.hwnd == name_edit { Action::EditName } else { Action::EditPort };
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.focus = Some(action);
                }
            });
        }
        move_focus_tab(hwnd, shift);
        return true;
    }

    // Leave typing and cursor keys inside EDIT controls to Windows / IME.
    if message.hwnd != hwnd {
        if key == VK_RETURN.0 && !is_ime_composing(message.hwnd) {
            save_current();
            return true;
        }
        return false;
    }

    handle_key(key, message.lParam.0 & (1 << 30) != 0)
}

fn is_ime_composing(edit: HWND) -> bool {
    let ctx = unsafe { ImmGetContext(edit) };
    if ctx.is_invalid() {
        return false;
    }
    let len = unsafe { ImmGetCompositionStringW(ctx, GCS_COMPSTR, None, 0) };
    let _ = unsafe { ImmReleaseContext(edit, ctx) };
    len > 0
}

pub(super) fn refresh_keep_unlocked() {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.keeps_screen_unlocked = state.server.settings.read().unwrap().keeps_screen_unlocked;
        Some(state.hwnd)
    });
    if let Some(hwnd) = hwnd {
        invalidate(hwnd);
    }
}

pub fn confirm_new_code(server: &Server, parent: HWND) {
    let question = format!("{}\n\n{}", text("settings.new_code_question", &[]), text("settings.new_code_note", &[]));
    let response = unsafe {
        MessageBoxW(
            Some(parent),
            &HSTRING::from(question),
            &HSTRING::from(text("settings.security", &[])),
            MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    if response == IDOK {
        match server.regenerate_pairing_code() {
            Ok(()) => pairing_qr::reload(),
            Err(error) => show_error(parent, "settings.code_failed", &error.to_string()),
        }
    }
}

pub fn show_error(parent: HWND, key: &str, detail: &str) {
    let message = format!("{}\n\n{}", text(key, &[]), detail);
    unsafe {
        MessageBoxW(
            Some(parent),
            &HSTRING::from(message),
            &HSTRING::from(text("settings.title", &[])),
            MB_OK | MB_ICONERROR,
        );
    }
}

// MARK: Window creation, DPI & appearance

fn create(server: Arc<Server>) -> Result<()> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: w!("DeskMeltSettings"),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };

    let sys_scale = unsafe { GetDpiForSystem() }.max(96) as f32 / 96.0;
    let (init_w, init_h) = outer_size_for(CLIENT_WIDTH, 600.0, sys_scale);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("DeskMeltSettings"),
            &HSTRING::from(text("settings.title", &[])),
            window_style(),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            init_w,
            init_h,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    super::tray::set_window_icons(hwnd);

    let scale = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0;
    let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok();
    let formats = D2dFormats::new(&write)?;

    let edit_font = make_edit_font(scale);
    let settings = server.settings.read().unwrap().clone();
    let name_edit = unsafe {
        let w = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            &HSTRING::from(settings.server_name.as_str()),
            WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            0,
            0,
            100,
            24,
            Some(hwnd),
            Some(HMENU(ID_NAME_EDIT as *mut _)),
            Some(instance.into()),
            None,
        )?;
        SendMessageW(w, WM_SETFONT, Some(WPARAM(edit_font.0 as usize)), Some(LPARAM(1)));
        let hint = HSTRING::from(server.computer_name.as_str());
        SendMessageW(w, EM_SETCUEBANNER, Some(WPARAM(1)), Some(LPARAM(hint.as_ptr() as isize)));
        let _ = SetWindowTheme(w, w!(""), w!(""));
        w
    };
    let port_str = server.arguments.port.unwrap_or(settings.port).to_string();
    let port_edit = unsafe {
        let w = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            &HSTRING::from(port_str.as_str()),
            WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32 | ES_NUMBER as u32),
            0,
            0,
            100,
            24,
            Some(hwnd),
            Some(HMENU(ID_PORT_EDIT as *mut _)),
            Some(instance.into()),
            None,
        )?;
        SendMessageW(w, WM_SETFONT, Some(WPARAM(edit_font.0 as usize)), Some(LPARAM(1)));
        SendMessageW(w, EM_SETLIMITTEXT, Some(WPARAM(5)), None);
        if server.arguments.port.is_some() {
            let _ = EnableWindow(w, false);
        }
        let _ = SetWindowTheme(w, w!(""), w!(""));
        w
    };

    let contrast = high_contrast().then(SystemColors::current);
    let dark = dm_win::theme::apps_use_dark_theme() && contrast.is_none();
    dm_win::theme::set_dark_title_bar(hwnd, dark);

    let (startup_enabled, startup_available) = match startup::is_enabled() {
        Ok(v) => (v, true),
        Err(error) => {
            crate::log!("startup status: {error}");
            (false, false)
        }
    };
    let pairing_code = server.pairing_code.read().unwrap().clone();
    let (status_text, network_note_text) = compute_network_texts(&server);
    let capture_supported = GraphicsCaptureSession::IsSupported().unwrap_or(false);
    let notification_access = notifications::access_status().ok();
    let is_elevated = dm_win::system_info::is_elevated();
    let elevated_control = Control::read(&server);
    let os_text = dm_win::system_info::os_description();

    let mut state = State {
        server,
        hwnd,
        name_edit,
        port_edit,
        edit_font,
        name_edit_bounds: None,
        port_edit_bounds: None,
        scale,
        dark,
        contrast,
        appearance_pending: false,
        factory,
        write,
        wic,
        target: None,
        about_bitmap: None,
        formats,
        page: 0,
        scroll: 0.0,
        content_height: 0.0,
        min_size: (0, 0),
        max_height: 0,
        startup_enabled,
        startup_available,
        keeps_screen_unlocked: settings.keeps_screen_unlocked,
        command_key: settings.command_key,
        pairing_code,
        copied_recently: false,
        allows_other_users: settings.allows_other_tailscale_users,
        allows_file_transfer: settings.allows_file_transfer,
        file_save_folder: settings.file_save_folder.clone(),
        forwards_notifications: settings.forwards_notifications,
        codec: settings.codec,
        max_frame_rate: settings.max_frame_rate,
        status_text,
        network_note_text,
        capture_supported,
        notification_access,
        is_elevated,
        elevated_control,
        is_changing_elevated_control: false,
        os_text,
        vigem_installed: None,
        tailscale_status: None,
        probe_in_flight: false,
        sysinfo_copied: false,
        last_update_check: updater::last_check(),
        saving: false,
        hits: Vec::new(),
        focus_items: Vec::new(),
        hover: None,
        pointer: None,
        is_tracking_pointer: false,
        focus: None,
        shows_keyboard_focus: false,
        has_keyboard_focus: false,
        open_combo: None,
        dragging_scrollbar: None,
        scrollbar_track: None,
        scrollbar_thumb: None,
    };

    let tallest_dip = measure_tallest_page(&state);
    let work = work_area(hwnd);
    let (fixed_width, wanted_height) = outer_size_for(CLIENT_WIDTH, tallest_dip + MARGIN, scale);
    let (_, min_height) = outer_size_for(CLIENT_WIDTH, MIN_CLIENT_HEIGHT, scale);
    let work_h = (work.bottom - work.top).max(min_height);
    let outer_height = wanted_height.min(work_h).max(min_height);
    state.min_size = (fixed_width, min_height);
    state.max_height = wanted_height.max(min_height);

    WINDOW.with(|slot| *slot.borrow_mut() = Some(state));
    spawn_system_probe(hwnd);

    unsafe {
        let _ = SetWindowPos(hwnd, None, 0, 0, fixed_width, outer_height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    fit_to_work_area(hwnd);
    unsafe {
        SetTimer(Some(hwnd), STATUS_TIMER, 1000, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    Ok(())
}

fn compute_network_texts(server: &Server) -> (String, String) {
    let status = match server.listen_error() {
        Some(reason) => text("settings.not_listening", &[("reason", reason)]),
        None => text("settings.listening", &[("port", server.port().to_string())]),
    };
    let mut note = text("settings.network_note", &[]);
    if let Some(port) = server.arguments.port {
        note.push('\n');
        note.push_str(&text("settings.port_override", &[("port", port.to_string())]));
    } else if server.settings.read().unwrap().port != server.port() {
        note.push('\n');
        note.push_str(&text("settings.restart_pending", &[]));
    }
    (status, note)
}

fn work_area(window: HWND) -> RECT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
        }
    }
}

fn fit_to_work_area(window: HWND) {
    let work = work_area(window);
    let mut frame = RECT::default();
    unsafe {
        if GetWindowRect(window, &mut frame).is_err() {
            return;
        }
    }
    let width = (frame.right - frame.left).min(work.right - work.left);
    let height = (frame.bottom - frame.top).min(work.bottom - work.top);
    let x = frame.left.min(work.right - width).max(work.left);
    let y = frame.top.min(work.bottom - height).max(work.top);
    unsafe {
        let _ = SetWindowPos(window, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
    }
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
    let data = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.appearance_pending = false;
        let contrast = high_contrast().then(SystemColors::current);
        let dark = dm_win::theme::apps_use_dark_theme() && contrast.is_none();
        state.dark = dark;
        state.contrast = contrast;
        state.target = None;
        state.about_bitmap = None;
        Some((state.hwnd, state.name_edit, state.port_edit, dark))
    });
    if let Some((hwnd, name_edit, port_edit, dark)) = data {
        dm_win::theme::set_dark_title_bar(hwnd, dark);
        invalidate(hwnd);
        invalidate(name_edit);
        invalidate(port_edit);
    }
}

fn apply_dpi(window: HWND, dpi: u32, suggested: Option<RECT>) {
    if dpi == 0 {
        return;
    }
    let scale = dpi as f32 / 96.0;
    let new_font = make_edit_font(scale);
    let data = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.scale = scale;
        state.about_bitmap = None;
        let tallest = measure_tallest_page(state);
        let (fixed_width, wanted_height) = outer_size_for(CLIENT_WIDTH, tallest + MARGIN, scale);
        let (_, min_height) = outer_size_for(CLIENT_WIDTH, MIN_CLIENT_HEIGHT, scale);
        state.min_size = (fixed_width, min_height);
        state.max_height = wanted_height.max(min_height);
        state.name_edit_bounds = None;
        state.port_edit_bounds = None;
        let old_font = if new_font.is_invalid() { None } else { Some(std::mem::replace(&mut state.edit_font, new_font)) };
        Some((state.target.clone(), state.name_edit, state.port_edit, old_font, fixed_width, min_height))
    });
    let Some((target, name_edit, port_edit, old_font, fixed_width, min_height)) = data else {
        if !new_font.is_invalid() {
            unsafe {
                let _ = DeleteObject(new_font.into());
            }
        }
        return;
    };
    if let Some(target) = target {
        unsafe { target.SetDpi(dpi as f32, dpi as f32) };
    }
    if let Some(old_font) = old_font {
        unsafe {
            SendMessageW(name_edit, WM_SETFONT, Some(WPARAM(new_font.0 as usize)), Some(LPARAM(1)));
            SendMessageW(port_edit, WM_SETFONT, Some(WPARAM(new_font.0 as usize)), Some(LPARAM(1)));
            let _ = DeleteObject(old_font.into());
        }
    }
    if let Some(rect) = suggested {
        let height = (rect.bottom - rect.top).max(min_height);
        unsafe {
            let _ = SetWindowPos(window, None, rect.left, rect.top, fixed_width, height, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    invalidate(window);
}

// MARK: Height estimation

fn measure_tallest_page(state: &State) -> f32 {
    let pages = visible_pages();
    let mut tallest = (pages.len() as f32 * PAGE_ROW_HEIGHT + 2.0 * MARGIN).max(MIN_CLIENT_HEIGHT);
    for p in pages {
        tallest = tallest.max(measure_page_height(state, p));
    }
    tallest
}

fn measure_page_height(state: &State, page: usize) -> f32 {
    let w = &state.write;
    let f = &state.formats;
    let mut y = MARGIN;
    match page {
        0 => {
            // General
            let n1 = measure_wrapped_height(w, &f.note, &text("settings.name_note", &[]), CONTENT_WIDTH - 8.0);
            let has_startup = state.server.arguments.instance.is_none();
            let c2 = (if has_startup { 48.0 } else { 0.0 }) + 48.0 + (48.0 + COMMAND_PICTURE_HEIGHT + 8.0);
            let n2 = measure_wrapped_height(w, &f.note, &text("settings.general_note", &[]), CONTENT_WIDTH - 8.0);
            y += 48.0 + 6.0 + n1 + SECTION_GAP + c2 + 6.0 + n2 + SECTION_GAP;
        }
        1 => {
            // Security
            let n1 = measure_wrapped_height(w, &f.note, &text("settings.pairing_note", &[]), CONTENT_WIDTH - 8.0);
            let n2 = measure_wrapped_height(w, &f.note, &text("settings.users_note", &[]), CONTENT_WIDTH - 8.0);
            let n3 = measure_wrapped_height(w, &f.note, &text("settings.files_note", &[]), CONTENT_WIDTH - 8.0);
            let n4 = measure_wrapped_height(w, &f.note, &text("settings.notifications_note", &[]), CONTENT_WIDTH - 8.0);
            y += 96.0 + 6.0 + n1 + SECTION_GAP
                + (48.0 + TAILSCALE_HEIGHT + 12.0) + 6.0 + n2 + SECTION_GAP
                + (48.0 + 76.0) + 6.0 + n3 + SECTION_GAP
                + 48.0 + 6.0 + n4 + SECTION_GAP;
        }
        2 => {
            // Video
            let n1 = measure_wrapped_height(w, &f.note, &text("settings.video_note", &[]), CONTENT_WIDTH - 8.0);
            // Two rows (Codec, Maximum Frame Rate), as `paint` draws them.
            y += 48.0 * 2.0 + 6.0 + n1 + SECTION_GAP;
            if let Some(reason) = &state.server.encoding_capabilities.hevc_unavailable {
                let n2 = measure_wrapped_height(w, &f.note, &text("settings.hevc_unavailable", &[("reason", reason.clone())]), CONTENT_WIDTH - 8.0);
                y += n2 + SECTION_GAP;
            }
        }
        3 => {
            // Network
            let n1 = measure_wrapped_height(w, &f.note, &state.network_note_text, CONTENT_WIDTH - 8.0);
            y += 96.0 + 6.0 + n1 + SECTION_GAP + 48.0 + SECTION_GAP;
        }
        4 => {
            // Permissions
            let c1 = measure_wrapped_height(w, &f.note, &text("settings.capture_note", &[]), SECTION_INNER_WIDTH - 110.0);
            let n_notif = measure_wrapped_height(w, &f.note, &text("settings.notification_access_note", &[]), SECTION_INNER_WIDTH - 110.0);
            let notif_has_button = matches!(state.notification_access, Some(notifications::Access::Unspecified | notifications::Access::Denied));
            let c2 = 22.0 + 4.0 + n_notif + 20.0 + if notif_has_button { 34.0 } else { 0.0 };
            let n_priv = measure_wrapped_height(w, &f.note, &text("settings.run_privilege_note", &[]), SECTION_INNER_WIDTH - 110.0);
            // Either of the two, as `paint` draws them.
            let c3 = match state.elevated_control {
                Some(control) => 48.0 + 6.0 + measure_wrapped_height(w, &f.note, &text(control.note_key(), &[]), CONTENT_WIDTH - 8.0),
                None => 22.0 + 4.0 + n_priv + 20.0,
            };
            let n_fw = measure_wrapped_height(w, &f.note, &text("settings.firewall_note", &[]), CONTENT_WIDTH - 8.0);
            y += (22.0 + 4.0 + c1 + 20.0) + SECTION_GAP + c2 + SECTION_GAP + c3 + SECTION_GAP + 46.0 + 6.0 + n_fw + SECTION_GAP;
        }
        UPDATES_PAGE => {
            let note_h = measure_wrapped_height(w, &f.note, &text("settings.updates_note", &[]), CONTENT_WIDTH - 8.0);
            y += 48.0 * 3.0 + SECTION_GAP + 48.0 + 6.0 + note_h + SECTION_GAP;
        }
        ABOUT_PAGE => {
            // About + System Information
            let tagline_h = measure_wrapped_height(w, &f.about_sub, &text("settings.about_tagline", &[]), CONTENT_WIDTH);
            let rows = server_system_info_rows(state);
            let mut card_h = 0.0;
            for (_, value, _) in &rows {
                let vh = measure_wrapped_height(w, &f.info_value, value, SECTION_INNER_WIDTH - 190.0).max(20.0);
                card_h += (vh + 20.0).max(40.0);
            }
            y += ABOUT_TOP_MARGIN + ABOUT_ICON_SIZE + 12.0 + 30.0 + 26.0 + tagline_h + 22.0 + 30.0 + card_h + SECTION_GAP;
        }
        _ => {}
    }
    y
}

// MARK: Direct2D painting

struct PaintCtx<'a> {
    c: Canvas<'a>,
    hits: &'a mut Vec<(Rect, Action)>,
    focus_items: &'a mut Vec<(Rect, Action)>,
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

    fn section_card(&self, rect: Rect) {
        self.c.fill_rounded(rect, 8.0, self.c.palette.section);
        self.c.outline_rounded(rect, 8.0, self.c.palette.divider, 1.0);
    }

    fn fit_button_width(&self, label: &str) -> f32 {
        (settings_d2d::measure_width(self.c.write, &self.c.formats.button, label) + 26.0)
            .ceil()
            .clamp(78.0, SECTION_INNER_WIDTH)
    }

    fn draw_button(&mut self, rect: Rect, label: &str, action: Action, enabled: bool, destructive: bool) {
        let hovered = if enabled { self.register(rect, action.clone()) } else { false };
        let focused = enabled && self.is_focused(&action);
        let radius = 6.0;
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
                self.c.fill_rounded(box_rect, radius, with_alpha(settings_d2d::WHITE, 0.12));
            }
            self.c.checkmark(box_rect, self.c.palette.button_text);
        } else {
            let fill = if hovered { self.c.palette.field_hover } else { self.c.palette.field };
            self.c.fill_rounded(box_rect, radius, fill);
            let border = if focused {
                self.c.palette.brand
            } else if enabled {
                self.c.palette.border
            } else {
                with_alpha(self.c.palette.border, 0.5)
            };
            self.c.outline_rounded(box_rect, radius, border, if focused { 1.8 } else { 1.2 });
        }
        if focused {
            self.focus_ring(box_rect, radius);
        }
        let text_rect = Rect::new(rect.x + box_size + 8.0, rect.y, (rect.w - box_size - 8.0).max(0.0), rect.h);
        let fg = if enabled { self.c.palette.text } else { self.c.palette.disabled };
        self.c.text(label, text_rect, &self.c.formats.body_vcenter, fg);
    }

    fn draw_dropdown(&mut self, rect: Rect, label: &str, enabled: bool, action: Action) {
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
        self.c.text(label, text_rect, &self.c.formats.body_vcenter, fg);
        let chevron_color = if enabled { self.c.palette.secondary } else { self.c.palette.disabled };
        self.c.chevron(rect.x + rect.w - chevron_w / 2.0, rect.y + rect.h / 2.0, 4.0, chevron_color);
    }

    fn draw_edit_pill(&mut self, rect: Rect, focused: bool, enabled: bool, action: Action) {
        if enabled {
            self.focus_items.push((rect, action));
        }
        let radius = 6.0;
        let fill = if enabled { self.c.palette.field } else { with_alpha(self.c.palette.field, 0.55) };
        self.c.fill_rounded(rect, radius, fill);
        let border = if focused && enabled { self.c.palette.brand } else { self.c.palette.border };
        self.c.outline_rounded(rect, radius, border, if focused && enabled { 1.8 } else { 1.0 });
    }

    fn draw_icon_button(&mut self, rect: Rect, glyph: &str, color: dm_win::d2d::D2D1_COLOR_F, action: Action) {
        let hovered = self.register(rect, action.clone());
        let focused = self.is_focused(&action);
        if hovered {
            self.c.fill_rounded(rect, 6.0, self.c.palette.hover);
        }
        self.c.text(glyph, rect, &self.c.formats.icon, color);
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

fn server_system_info_rows(state: &State) -> Vec<(String, String, InfoTone)> {
    let caps = &state.server.encoding_capabilities;
    let mut rows = Vec::new();
    rows.push((text("settings.os", &[]), state.os_text.clone(), InfoTone::Neutral));
    if let Some(gpu) = &caps.gpu_name {
        rows.push((text("settings.gpu", &[]), gpu.clone(), InfoTone::Neutral));
    }
    let encode_row = |label_key: &str, codec: VideoCodec| {
        let label = text(label_key, &[]);
        if caps.supports(codec) {
            let value = match caps.encoder_name(codec) {
                Some(name) => text("settings.hardware_named", &[("name", name.to_string())]),
                None => text("settings.hardware", &[]),
            };
            (label, value, InfoTone::Success)
        } else {
            (label, text("settings.unavailable", &[]), InfoTone::Danger)
        }
    };
    rows.push(encode_row("settings.hevc_encode", VideoCodec::Hevc));
    rows.push(encode_row("settings.h264_encode", VideoCodec::H264));

    let (vigem_value, vigem_tone) = match state.vigem_installed {
        None => (text("settings.checking", &[]), InfoTone::Neutral),
        Some(true) => (text("settings.installed", &[]), InfoTone::Success),
        Some(false) => (text("settings.not_installed", &[]), InfoTone::Neutral),
    };
    rows.push((text("settings.virtual_gamepad", &[]), vigem_value, vigem_tone));

    let (ts_value, ts_tone) = match &state.tailscale_status {
        None => (text("settings.checking", &[]), InfoTone::Neutral),
        Some(dm_win::tailscale::ProbeStatus::Connected(addr)) => {
            (text("settings.connected_addr", &[("address", addr.clone())]), InfoTone::Success)
        }
        Some(dm_win::tailscale::ProbeStatus::NotLoggedIn) => (text("settings.not_logged_in", &[]), InfoTone::Warning),
        Some(dm_win::tailscale::ProbeStatus::NotRunning) => (text("settings.not_running", &[]), InfoTone::Warning),
        Some(dm_win::tailscale::ProbeStatus::NotInstalled) => (text("settings.not_installed", &[]), InfoTone::Warning),
    };
    rows.push((text("settings.tailscale", &[]), ts_value, ts_tone));
    rows
}

fn ensure_about_bitmap(state: &mut State, target: &ID2D1HwndRenderTarget) -> Option<ID2D1Bitmap> {
    if state.about_bitmap.is_none()
        && let Some(wic) = &state.wic
    {
        let pixels = (ABOUT_ICON_SIZE * state.scale).round().max(16.0) as u32;
        let icon = tray::icon_of_size(pixels);
        state.about_bitmap = bitmap_from_hicon(wic, target, icon);
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
    state.about_bitmap.clone()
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
            Ok(target) => state.target = Some(target),
            Err(error) => {
                crate::log!("server settings render target: {error}");
                return None;
            }
        }
    }
    state.target.clone()
}

/// Computes the edit child bounds (if visible inside the content pane) and paints the frame in one pass.
fn paint(state: &mut State) -> (Option<Rect>, Option<Rect>) {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(state.hwnd, &mut client);
    }
    let (pixel_w, pixel_h) = (client.right.max(1) as u32, client.bottom.max(1) as u32);
    let Some(target) = ensure_target(state, pixel_w, pixel_h) else { return (None, None) };
    let (width, height) = (pixel_w as f32 / state.scale, pixel_h as f32 / state.scale);
    let palette = appearance_palette(state.dark, state.contrast);

    state.hits.clear();
    state.focus_items.clear();
    state.scrollbar_track = None;
    state.scrollbar_thumb = None;

    let active_page = state.page;
    let scroll = state.scroll;
    let pointer = state.pointer;
    let focus = state.focus.clone();
    let shows_focus = state.has_keyboard_focus && state.shows_keyboard_focus;
    let open_combo = state.open_combo.clone();
    let is_dragging_scrollbar = state.dragging_scrollbar.is_some();
    let focused_hwnd = unsafe { GetFocus() };
    let name_focused = focused_hwnd == state.name_edit;
    let port_focused = focused_hwnd == state.port_edit;

    // Snapshot form fields for borrowing clarity.
    let has_startup = state.server.arguments.instance.is_none();
    let port_overridden = state.server.arguments.port.is_some();
    let hevc_reason = state.server.encoding_capabilities.hevc_unavailable.clone();
    let startup_enabled = state.startup_enabled;
    let startup_available = state.startup_available;
    let keeps_unlocked = state.keeps_screen_unlocked;
    let command_key = state.command_key;
    let pairing_code = state.pairing_code.clone();
    let copied_recently = state.copied_recently;
    let allows_other_users = state.allows_other_users;
    let allows_file_transfer = state.allows_file_transfer;
    let file_save_folder = state.file_save_folder.clone();
    let forwards_notifications = state.forwards_notifications;
    let codec = state.codec;
    let max_frame_rate = state.max_frame_rate;
    let status_text = state.status_text.clone();
    let network_note = state.network_note_text.clone();
    let capture_supported = state.capture_supported;
    let notification_access = state.notification_access;
    let is_elevated = state.is_elevated;
    let elevated_control = state.elevated_control;
    let is_changing_elevated_control = state.is_changing_elevated_control;
    let sysinfo_copied = state.sysinfo_copied;
    let last_update_check = state.last_update_check;
    let system_rows = if active_page == ABOUT_PAGE { server_system_info_rows(state) } else { Vec::new() };
    let about_bitmap = if active_page == ABOUT_PAGE { ensure_about_bitmap(state, &target) } else { None };

    unsafe {
        target.BeginDraw();
        target.Clear(Some(&palette.background));
    }

    let mut name_edit_rect: Option<Rect> = None;
    let mut port_edit_rect: Option<Rect> = None;
    let content_height;

    {
        let canvas = Canvas::new(&target, &state.factory, &state.write, &state.formats, palette, state.dark, state.contrast.is_some());
        let mut ctx = PaintCtx {
            c: canvas,
            hits: &mut state.hits,
            focus_items: &mut state.focus_items,
            pointer,
            focus: focus.as_ref(),
            shows_focus,
            open_combo: open_combo.as_ref(),
            viewport: Rect::new(0.0, 0.0, SIDEBAR, height),
        };

        // 1. Sidebar (exact same look as Windows client settings)
        paint_sidebar(&mut ctx, active_page, height);

        // 2. Scrollable content pane
        let pane_viewport = Rect::new(SIDEBAR, 0.0, (width - SIDEBAR).max(0.0), height);
        ctx.viewport = pane_viewport;
        ctx.c.push_clip(pane_viewport);

        let left = SIDEBAR + MARGIN;
        let top = MARGIN - scroll;
        let inner_x = left + SECTION_PAD_X;
        let inner_w = SECTION_INNER_WIDTH;
        let mut y = top;

        match active_page {
            0 => {
                // General: Card 1 (Name)
                let row_h = 48.0;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, row_h));
                ctx.c.text(&text("settings.name", &[]), Rect::new(inner_x, y, 160.0, row_h), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
                let pill = Rect::new(inner_x + inner_w - 256.0, y + (row_h - CONTROL_HEIGHT) / 2.0, 256.0, CONTROL_HEIGHT);
                ctx.draw_edit_pill(pill, name_focused, true, Action::EditName);
                if pill.y >= 4.0 && pill.y + pill.h <= height - 4.0 {
                    name_edit_rect = Some(Rect::new(pill.x + 8.0, pill.y + 5.0, (pill.w - 16.0).max(0.0), (pill.h - 10.0).max(0.0)));
                }
                y += row_h + 6.0;

                let name_note = text("settings.name_note", &[]);
                let nh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &name_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&name_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, nh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += nh + SECTION_GAP;

                // General: Card 2 (Launch at Login, Keep Screen Unlocked, Command Key + diagram)
                let cmd_row_h = 48.0 + COMMAND_PICTURE_HEIGHT + 8.0;
                let card2_h = (if has_startup { row_h } else { 0.0 }) + row_h + cmd_row_h;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card2_h));
                let mut ry = y;
                let mut drew = false;
                if has_startup {
                    ctx.draw_checkbox(Rect::new(inner_x, ry + SECTION_ROW_PAD_Y, inner_w, CONTROL_HEIGHT), &text("settings.startup", &[]), startup_enabled, startup_available, Action::ToggleStartup);
                    ry += row_h;
                    drew = true;
                }
                if drew {
                    ctx.c.line((inner_x, ry), (inner_x + inner_w, ry), ctx.c.palette.divider, 1.0);
                }
                ctx.draw_checkbox(Rect::new(inner_x, ry + SECTION_ROW_PAD_Y, inner_w, CONTROL_HEIGHT), &text("settings.keep_unlocked", &[]), keeps_unlocked, true, Action::ToggleKeepUnlocked);
                ry += row_h;
                ctx.c.line((inner_x, ry), (inner_x + inner_w, ry), ctx.c.palette.divider, 1.0);

                ctx.c.text(&text("settings.command_key", &[]), Rect::new(inner_x, ry + SECTION_ROW_PAD_Y, 190.0, CONTROL_HEIGHT), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
                let choices = [
                    text("settings.command_control", &[]),
                    text("settings.command_windows", &[]),
                    text("settings.command_split", &[]),
                ];
                let chosen = choices.get(command_key.index()).map(String::as_str).unwrap_or("");
                let combo_x = inner_x + 196.0;
                let combo_w = inner_w - 196.0;
                ctx.draw_dropdown(Rect::new(combo_x, ry + SECTION_ROW_PAD_Y, combo_w, CONTROL_HEIGHT), chosen, true, Action::CommandKeyMenu);
                let (l_key, r_key) = command_key.targets();
                let cap_rows = [
                    (text("settings.command_left", &[]), l_key.to_string()),
                    (text("settings.command_right", &[]), r_key.to_string()),
                ];
                settings_d2d::paint_command_keys(&ctx.c, combo_x, ry + SECTION_ROW_PAD_Y + CONTROL_HEIGHT + 8.0, &cap_rows);
                y += card2_h + 6.0;

                let gen_note = text("settings.general_note", &[]);
                let gh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &gen_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&gen_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, gh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += gh + SECTION_GAP;
            }
            1 => {
                // Security: Card 1 (Pairing Code + left-aligned Copy / Show QR Code… / New Code… like Mac, and Pair with
                // Code… on a row of its own: four buttons do not fit one row in Japanese)
                let row_h = 48.0;
                let card1_h = row_h * 3.0;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card1_h));
                ctx.c.text(&text("settings.pairing_code", &[]), Rect::new(inner_x, y, 160.0, row_h), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
                ctx.c.text(&pairing_code, Rect::new(inner_x + 160.0, y, inner_w - 160.0, row_h), &ctx.c.formats.mono_right, ctx.c.palette.text);
                ctx.c.line((inner_x, y + row_h), (inner_x + inner_w, y + row_h), ctx.c.palette.divider, 1.0);

                let copy_label = text(if copied_recently { "settings.copied" } else { "settings.copy" }, &[]);
                let qr_label = text("settings.show_qr", &[]);
                let new_label = text("settings.new_code", &[]);
                let btn_y = y + row_h + (row_h - CONTROL_HEIGHT) / 2.0;
                let mut bx = inner_x;
                let cw = ctx.fit_button_width(&copy_label);
                ctx.draw_button(Rect::new(bx, btn_y, cw, CONTROL_HEIGHT), &copy_label, Action::CopyCode, true, false);
                bx += cw + 8.0;
                let qw = ctx.fit_button_width(&qr_label);
                ctx.draw_button(Rect::new(bx, btn_y, qw, CONTROL_HEIGHT), &qr_label, Action::ShowQr, true, false);
                bx += qw + 8.0;
                let nw = ctx.fit_button_width(&new_label);
                ctx.draw_button(Rect::new(bx, btn_y, nw, CONTROL_HEIGHT), &new_label, Action::NewCode, true, false);
                ctx.c.line((inner_x, y + 2.0 * row_h), (inner_x + inner_w, y + 2.0 * row_h), ctx.c.palette.divider, 1.0);
                let pair_label = text("settings.pair_with_code", &[]);
                let pw = ctx.fit_button_width(&pair_label);
                ctx.draw_button(Rect::new(inner_x, btn_y + row_h, pw, CONTROL_HEIGHT), &pair_label, Action::PairWithCode, true, false);
                y += card1_h + 6.0;

                let p_note = text("settings.pairing_note", &[]);
                let ph = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &p_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&p_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, ph), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += ph + SECTION_GAP;

                // Security: Card 2 (Allow Other Tailscale Users + diagram)
                let card2_h = row_h + TAILSCALE_HEIGHT + 12.0;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card2_h));
                ctx.draw_checkbox(Rect::new(inner_x, y + SECTION_ROW_PAD_Y, inner_w, CONTROL_HEIGHT), &text("settings.allow_users", &[]), allows_other_users, true, Action::ToggleAllowUsers);
                settings_d2d::paint_tailscale(&ctx.c, left + (CONTENT_WIDTH - TAILSCALE_WIDTH) / 2.0, y + row_h, TAILSCALE_WIDTH, allows_other_users);
                y += card2_h + 6.0;

                let u_note = text("settings.users_note", &[]);
                let uh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &u_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&u_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, uh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += uh + SECTION_GAP;

                // Security: Card 3 (Allow File Transfer + Save Folder)
                let has_custom_folder = !file_save_folder.trim().is_empty();
                let folder_row_h = 74.0;
                let card3_h = row_h + folder_row_h;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card3_h));
                ctx.draw_checkbox(Rect::new(inner_x, y + SECTION_ROW_PAD_Y, inner_w, CONTROL_HEIGHT), &text("settings.allow_files", &[]), allows_file_transfer, true, Action::ToggleAllowFiles);
                ctx.c.line((inner_x, y + row_h), (inner_x + inner_w, y + row_h), ctx.c.palette.divider, 1.0);

                let fy = y + row_h + 10.0;
                let fg_label = if allows_file_transfer { ctx.c.palette.text } else { ctx.c.palette.disabled };
                let fg_path = if allows_file_transfer { ctx.c.palette.secondary } else { ctx.c.palette.disabled };
                let shown_folder = if has_custom_folder {
                    file_save_folder.trim().to_string()
                } else {
                    known_folder::downloads().to_string_lossy().into_owned()
                };
                ctx.c.text(&text("settings.save_folder", &[]), Rect::new(inner_x, fy, 110.0, 22.0), &ctx.c.formats.body_vcenter, fg_label);
                ctx.c.text(&shown_folder, Rect::new(inner_x + 114.0, fy, inner_w - 114.0, 22.0), &ctx.c.formats.body_right_vcenter, fg_path);

                let f_btn_y = fy + 28.0;
                let choose_label = text("settings.choose_folder", &[]);
                let choose_w = ctx.fit_button_width(&choose_label);
                if has_custom_folder {
                    let dl_label = text("settings.use_downloads", &[]);
                    let dl_w = ctx.fit_button_width(&dl_label);
                    ctx.draw_button(Rect::new(inner_x + inner_w - dl_w, f_btn_y, dl_w, 26.0), &dl_label, Action::UseDownloads, allows_file_transfer, false);
                    ctx.draw_button(Rect::new(inner_x + inner_w - dl_w - 8.0 - choose_w, f_btn_y, choose_w, 26.0), &choose_label, Action::ChooseFolder, allows_file_transfer, false);
                } else {
                    ctx.draw_button(Rect::new(inner_x + inner_w - choose_w, f_btn_y, choose_w, 26.0), &choose_label, Action::ChooseFolder, allows_file_transfer, false);
                }
                y += card3_h + 6.0;

                let f_note = text("settings.files_note", &[]);
                let fh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &f_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&f_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, fh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += fh + SECTION_GAP;

                // Security: Card 4 (Forward Notifications)
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, row_h));
                ctx.draw_checkbox(Rect::new(inner_x, y + SECTION_ROW_PAD_Y, inner_w, CONTROL_HEIGHT), &text("settings.forward_notifications", &[]), forwards_notifications, true, Action::ToggleForwardNotifications);
                y += row_h + 6.0;

                let n_note = text("settings.notifications_note", &[]);
                let nnh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &n_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&n_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, nnh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += nnh + SECTION_GAP;
            }
            2 => {
                // Video: single grouped card (Codec, Maximum Frame Rate). No resolution row: the server chooses its capture scale
                // steps itself (W-124), so there is nothing to choose (the Mac server has a choice).
                let row_h = 48.0;
                let card_h = row_h * 2.0;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card_h));
                let combo_w = 210.0;
                let combo_x = inner_x + inner_w - combo_w;

                // Row 1: Codec
                ctx.c.text(&text("settings.codec", &[]), Rect::new(inner_x, y, inner_w - combo_w - 8.0, row_h), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
                let codec_choices = [text("settings.automatic", &[]), "HEVC".into(), "H.264".into()];
                let codec_label = codec_choices.get(codec.index()).map(String::as_str).unwrap_or("");
                ctx.draw_dropdown(Rect::new(combo_x, y + SECTION_ROW_PAD_Y, combo_w, CONTROL_HEIGHT), codec_label, true, Action::CodecMenu);

                // Row 2: Maximum Frame Rate
                let r2 = y + row_h;
                ctx.c.line((inner_x, r2), (inner_x + inner_w, r2), ctx.c.palette.divider, 1.0);
                ctx.c.text(&text("settings.frame_rate", &[]), Rect::new(inner_x, r2, inner_w - combo_w - 8.0, row_h), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
                let fps_label = if max_frame_rate == 30 { "30 fps" } else { "60 fps" };
                ctx.draw_dropdown(Rect::new(combo_x, r2 + SECTION_ROW_PAD_Y, combo_w, CONTROL_HEIGHT), fps_label, true, Action::FrameRateMenu);
                y += card_h + 6.0;

                let v_note = text("settings.video_note", &[]);
                let vh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &v_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&v_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, vh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += vh + SECTION_GAP;

                if let Some(reason) = hevc_reason {
                    let h_note = text("settings.hevc_unavailable", &[("reason", reason)]);
                    let hh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &h_note, CONTENT_WIDTH - 8.0);
                    ctx.c.text(&h_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, hh), &ctx.c.formats.note, ctx.c.palette.secondary);
                    y += hh + SECTION_GAP;
                }
            }
            3 => {
                // Network: Card 1 (Port + Status)
                let row_h = 48.0;
                let card1_h = row_h * 2.0;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card1_h));
                ctx.c.text(&text("settings.port", &[]), Rect::new(inner_x, y, 160.0, row_h), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
                let pill = Rect::new(inner_x + inner_w - 150.0, y + (row_h - CONTROL_HEIGHT) / 2.0, 150.0, CONTROL_HEIGHT);
                ctx.draw_edit_pill(pill, port_focused, !port_overridden, Action::EditPort);
                if pill.y >= 4.0 && pill.y + pill.h <= height - 4.0 {
                    port_edit_rect = Some(Rect::new(pill.x + 8.0, pill.y + 5.0, (pill.w - 16.0).max(0.0), (pill.h - 10.0).max(0.0)));
                }

                let r2 = y + row_h;
                ctx.c.line((inner_x, r2), (inner_x + inner_w, r2), ctx.c.palette.divider, 1.0);
                ctx.c.text(&text("settings.status", &[]), Rect::new(inner_x, r2, 120.0, row_h), &ctx.c.formats.body_vcenter, ctx.c.palette.text);
                ctx.c.text(&status_text, Rect::new(inner_x + 124.0, r2, inner_w - 124.0, row_h), &ctx.c.formats.body_right_vcenter, ctx.c.palette.secondary);
                y += card1_h + 6.0;

                let nh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &network_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&network_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, nh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += nh + SECTION_GAP;

                // Network: Card 2 (Open Settings Folder)
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, row_h));
                let folder_label = text("tray.settings_folder", &[]);
                let fw = ctx.fit_button_width(&folder_label);
                ctx.draw_button(Rect::new(inner_x, y + (row_h - CONTROL_HEIGHT) / 2.0, fw, CONTROL_HEIGHT), &folder_label, Action::OpenSettingsFolder, true, false);
                y += row_h + SECTION_GAP;
            }
            4 => {
                // Permissions: Card 1 (Screen Capture)
                let cap_note = text("settings.capture_note", &[]);
                let cap_nh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &cap_note, inner_w - 110.0);
                let card1_h = 22.0 + 4.0 + cap_nh + 20.0;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card1_h));

                ctx.c.text(&text("settings.capture", &[]), Rect::new(inner_x, y + 10.0, inner_w - 110.0, 22.0), &ctx.c.formats.body, ctx.c.palette.text);
                let status_str = if capture_supported {
                    format!("✓ {}", text("settings.available", &[]))
                } else {
                    text("settings.unavailable", &[])
                };
                let status_col = if capture_supported && !ctx.c.high_contrast {
                    ctx.c.palette.success
                } else if !capture_supported && !ctx.c.high_contrast {
                    ctx.c.palette.danger
                } else {
                    ctx.c.palette.text
                };
                ctx.c.text(&status_str, Rect::new(inner_x + inner_w - 110.0, y + 10.0, 110.0, 22.0), &ctx.c.formats.body_right_vcenter, status_col);
                ctx.c.text(&cap_note, Rect::new(inner_x, y + 34.0, inner_w - 110.0, cap_nh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += card1_h + SECTION_GAP;

                // Permissions: Card 2 (Notification Access)
                let notif_note = text("settings.notification_access_note", &[]);
                let notif_nh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &notif_note, inner_w - 110.0);
                let notif_action = match notification_access {
                    Some(notifications::Access::Unspecified) => Some((text("settings.allow_button", &[]), Action::RequestNotificationAccess)),
                    Some(notifications::Access::Denied) => Some((text("settings.open_settings", &[]), Action::OpenNotificationSettings)),
                    _ => None,
                };
                let card2_h = 22.0 + 4.0 + notif_nh + 20.0 + if notif_action.is_some() { 34.0 } else { 0.0 };
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card2_h));
                ctx.c.text(&text("settings.notification_access", &[]), Rect::new(inner_x, y + 10.0, inner_w - 110.0, 22.0), &ctx.c.formats.body, ctx.c.palette.text);
                let (notif_status, notif_col) = match notification_access {
                    Some(notifications::Access::Allowed) => (
                        format!("✓ {}", text("settings.allowed", &[])),
                        if ctx.c.high_contrast { ctx.c.palette.text } else { ctx.c.palette.success },
                    ),
                    Some(notifications::Access::Denied) => (
                        text("settings.denied", &[]),
                        if ctx.c.high_contrast { ctx.c.palette.text } else { ctx.c.palette.danger },
                    ),
                    Some(notifications::Access::Unspecified) => (
                        text("settings.not_set", &[]),
                        if ctx.c.high_contrast { ctx.c.palette.text } else { ctx.c.palette.warning },
                    ),
                    None => (text("settings.unavailable", &[]), ctx.c.palette.secondary),
                };
                ctx.c.text(&notif_status, Rect::new(inner_x + inner_w - 110.0, y + 10.0, 110.0, 22.0), &ctx.c.formats.body_right_vcenter, notif_col);
                ctx.c.text(&notif_note, Rect::new(inner_x, y + 34.0, inner_w - 110.0, notif_nh), &ctx.c.formats.note, ctx.c.palette.secondary);
                if let Some((btn_label, btn_action)) = notif_action {
                    let bw = ctx.fit_button_width(&btn_label);
                    ctx.draw_button(Rect::new(inner_x, y + 34.0 + notif_nh + 10.0, bw, 26.0), &btn_label, btn_action, true, false);
                }
                y += card2_h + SECTION_GAP;

                // Permissions: Card 3: with the input service, control of administrator windows and prompts (W-136); without
                // it, whether this server runs as administrator.
                if let Some(control) = elevated_control {
                    let row_h = 48.0;
                    ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, row_h));
                    ctx.draw_checkbox(Rect::new(inner_x, y + SECTION_ROW_PAD_Y, inner_w, CONTROL_HEIGHT), &text("settings.elevated_control", &[]), control.is_on, control.can_change() && !is_changing_elevated_control, Action::ToggleElevatedControl);
                    y += row_h + 6.0;

                    let note = text(control.note_key(), &[]);
                    let nh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &note, CONTENT_WIDTH - 8.0);
                    ctx.c.text(&note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, nh), &ctx.c.formats.note, ctx.c.palette.secondary);
                    y += nh + SECTION_GAP;
                } else {
                    let priv_note = text("settings.run_privilege_note", &[]);
                    let priv_nh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &priv_note, inner_w - 110.0);
                    let card3_h = 22.0 + 4.0 + priv_nh + 20.0;
                    ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card3_h));
                    ctx.c.text(&text("settings.run_privilege", &[]), Rect::new(inner_x, y + 10.0, inner_w - 110.0, 22.0), &ctx.c.formats.body, ctx.c.palette.text);
                    let (priv_status, priv_col) = match is_elevated {
                        Some(true) => (
                            text("settings.administrator", &[]),
                            if ctx.c.high_contrast { ctx.c.palette.text } else { ctx.c.palette.success },
                        ),
                        Some(false) => (text("settings.standard_user", &[]), ctx.c.palette.secondary),
                        None => (text("settings.unavailable", &[]), ctx.c.palette.secondary),
                    };
                    ctx.c.text(&priv_status, Rect::new(inner_x + inner_w - 110.0, y + 10.0, 110.0, 22.0), &ctx.c.formats.body_right_vcenter, priv_col);
                    ctx.c.text(&priv_note, Rect::new(inner_x, y + 34.0, inner_w - 110.0, priv_nh), &ctx.c.formats.note, ctx.c.palette.secondary);
                    y += card3_h + SECTION_GAP;
                }

                // Permissions: Card 4 (Windows Firewall shortcut)
                let btn_row_h = 46.0;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, btn_row_h));
                let fw_label = text("settings.firewall", &[]);
                let bw = ctx.fit_button_width(&fw_label);
                ctx.draw_button(Rect::new(inner_x, y + (btn_row_h - 26.0) / 2.0, bw, 26.0), &fw_label, Action::OpenFirewall, true, false);
                y += btn_row_h + 6.0;

                let fw_note = text("settings.firewall_note", &[]);
                let fwh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &fw_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&fw_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, fwh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += fwh + SECTION_GAP;
            }
            UPDATES_PAGE => {
                // Updates: Card 1 (Current Version, Last Checked, Check for Updates…)
                let row_h = 48.0;
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, row_h * 3.0));
                let last_checked = last_update_check.map_or_else(|| text("settings.never", &[]), dm_win::locale::date_and_time);
                let rows = [("settings.current_version", env!("CARGO_PKG_VERSION").to_string()), ("settings.last_checked", last_checked)];
                for (key, value) in rows {
                    let row = Rect::new(inner_x, y, inner_w, row_h);
                    ctx.c.text(&text(key, &[]), row, &ctx.c.formats.body_vcenter, ctx.c.palette.text);
                    ctx.c.text(&value, row, &ctx.c.formats.body_right_vcenter, ctx.c.palette.secondary);
                    y += row_h;
                    ctx.c.line((inner_x, y), (inner_x + inner_w, y), ctx.c.palette.divider, 1.0);
                }
                let check_label = text("settings.check_updates", &[]);
                let bw = ctx.fit_button_width(&check_label);
                ctx.draw_button(Rect::new(inner_x, y + SECTION_ROW_PAD_Y, bw, CONTROL_HEIGHT), &check_label, Action::CheckForUpdates, true, false);
                y += row_h + SECTION_GAP;

                // Updates: Card 2 (Check for Updates Automatically)
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, row_h));
                ctx.draw_checkbox(Rect::new(inner_x, y + SECTION_ROW_PAD_Y, inner_w, CONTROL_HEIGHT), &text("settings.check_updates_automatically", &[]), updater::checks_automatically(), true, Action::ToggleAutomaticUpdateChecks);
                y += row_h + 6.0;
                let updates_note = text("settings.updates_note", &[]);
                let unh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.note, &updates_note, CONTENT_WIDTH - 8.0);
                ctx.c.text(&updates_note, Rect::new(left + 4.0, y, CONTENT_WIDTH - 8.0, unh), &ctx.c.formats.note, ctx.c.palette.secondary);
                y += unh + SECTION_GAP;
            }
            ABOUT_PAGE => {
                // About + System Information
                y += ABOUT_TOP_MARGIN;
                if let Some(bitmap) = about_bitmap.as_ref() {
                    let icon_x = left + (CONTENT_WIDTH - ABOUT_ICON_SIZE) / 2.0;
                    ctx.c.bitmap(bitmap, Rect::new(icon_x, y, ABOUT_ICON_SIZE, ABOUT_ICON_SIZE));
                }
                y += ABOUT_ICON_SIZE + 12.0;
                ctx.c.text("DeskMelt Server", Rect::new(left, y, CONTENT_WIDTH, 26.0), &ctx.c.formats.about_title, ctx.c.palette.text);
                y += 30.0;
                let version = text(
                    "settings.about_version",
                    &[("version", env!("CARGO_PKG_VERSION").to_string()), ("protocol", dm_protocol::PROTOCOL_VERSION.to_string())],
                );
                ctx.c.text(&version, Rect::new(left, y, CONTENT_WIDTH, 22.0), &ctx.c.formats.about_sub, ctx.c.palette.secondary);
                y += 26.0;
                let tagline = text("settings.about_tagline", &[]);
                let tagline_h = measure_wrapped_height(ctx.c.write, &ctx.c.formats.about_sub, &tagline, CONTENT_WIDTH);
                ctx.c.text(&tagline, Rect::new(left, y, CONTENT_WIDTH, tagline_h), &ctx.c.formats.about_sub, ctx.c.palette.secondary);
                y += tagline_h + 22.0;

                // Section header with compact icon copy button (same glyph as tray panel)
                ctx.c.text(&text("settings.system_info", &[]), Rect::new(left + 4.0, y + 4.0, CONTENT_WIDTH - 40.0, 22.0), &ctx.c.formats.heading, ctx.c.palette.secondary);
                let copy_rect = Rect::new(left + CONTENT_WIDTH - 28.0, y, 28.0, 28.0);
                let copy_glyph = if sysinfo_copied { "\u{E73E}" } else { "\u{E8C8}" };
                let copy_col = if sysinfo_copied && !ctx.c.high_contrast { ctx.c.palette.success } else { ctx.c.palette.secondary };
                ctx.draw_icon_button(copy_rect, copy_glyph, copy_col, Action::CopySystemInfo);
                y += 30.0;

                let label_w = 180.0;
                let val_w = inner_w - label_w - 10.0;
                let row_heights: Vec<f32> = system_rows
                    .iter()
                    .map(|(_, value, _)| {
                        let vh = measure_wrapped_height(ctx.c.write, &ctx.c.formats.info_value, value, val_w).max(20.0);
                        (vh + 20.0).max(40.0)
                    })
                    .collect();
                let card_h: f32 = row_heights.iter().sum();
                ctx.section_card(Rect::new(left, y, CONTENT_WIDTH, card_h));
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
                y += card_h + SECTION_GAP;
            }
            _ => {}
        }

        content_height = (y - top) + MARGIN * 2.0;
        ctx.c.pop_clip();

        // 3. Slim custom Direct2D vertical scrollbar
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
        crate::log!("server settings EndDraw failed ({error}); recreating target");
        state.target = None;
        state.about_bitmap = None;
        invalidate(state.hwnd);
    }

    (name_edit_rect, port_edit_rect)
}

fn paint_sidebar(ctx: &mut PaintCtx, active_page: usize, height: f32) {
    ctx.c.fill_rect(Rect::new(0.0, 0.0, SIDEBAR, height), ctx.c.palette.sidebar);
    ctx.c.line((SIDEBAR - 0.5, 0.0), (SIDEBAR - 0.5, height), ctx.c.palette.divider, 1.0);

    let mut y = 12.0;
    for index in visible_pages() {
        let (key, glyph) = PAGES[index];
        let row = Rect::new(10.0, y, SIDEBAR - 20.0, PAGE_ROW_HEIGHT);
        let action = Action::SelectPage(index);
        let hovered = ctx.register(row, action.clone());
        let selected = active_page == index;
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
        ctx.c.text(glyph, Rect::new(row.x + 8.0, row.y, 24.0, row.h), &ctx.c.formats.icon, fg);
        ctx.c.text(&text(key, &[]), Rect::new(row.x + 36.0, row.y, row.w - 42.0, row.h), &ctx.c.formats.body_vcenter, fg);
        y += PAGE_ROW_HEIGHT + 2.0;
    }
}

/// Positions or hides the two native `EDIT` children without borrowing `WINDOW` across `MoveWindow`/`ShowWindow`.
fn sync_edit_children(name_rect: Option<Rect>, port_rect: Option<Rect>) {
    let info = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        let to_px = |opt: Option<Rect>| {
            opt.map(|r| {
                (
                    (r.x * state.scale).round() as i32,
                    (r.y * state.scale).round() as i32,
                    (r.w * state.scale).round() as i32,
                    (r.h * state.scale).round() as i32,
                )
            })
        };
        let nb = to_px(name_rect);
        let pb = to_px(port_rect);
        let name_moved = state.name_edit_bounds != nb;
        let port_moved = state.port_edit_bounds != pb;
        state.name_edit_bounds = nb;
        state.port_edit_bounds = pb;
        Some((state.hwnd, state.name_edit, nb, name_moved, state.port_edit, pb, port_moved))
    });
    let Some((hwnd, name_edit, nb, name_moved, port_edit, pb, port_moved)) = info else { return };
    for (edit, bounds, moved) in [(name_edit, nb, name_moved), (port_edit, pb, port_moved)] {
        unsafe {
            if let Some((x, y, w, h)) = bounds {
                if moved {
                    let _ = MoveWindow(edit, x, y, w, h, true);
                }
                let _ = ShowWindow(edit, SW_SHOW);
            } else {
                if GetFocus() == edit {
                    let _ = SetFocus(Some(hwnd));
                }
                let _ = ShowWindow(edit, SW_HIDE);
            }
        }
    }
}

// MARK: Persistence & Actions

fn save_current() -> bool {
    let snapshot = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        if state.saving {
            return None;
        }
        state.saving = true;
        Some((
            state.hwnd,
            state.server.clone(),
            state.name_edit,
            state.port_edit,
            state.max_frame_rate,
            state.codec,
            state.command_key,
            state.allows_other_users,
            state.allows_file_transfer,
            state.forwards_notifications,
            state.keeps_screen_unlocked,
            state.file_save_folder.clone(),
        ))
    });
    let Some((
        hwnd,
        server,
        name_edit,
        port_edit,
        frame_rate,
        codec,
        command_key,
        allows_other_users,
        allows_file_transfer,
        forwards_notifications,
        keeps_screen_unlocked,
        save_folder,
    )) = snapshot
    else {
        return true;
    };

    let form = SettingsForm {
        name: window_text(name_edit),
        port: if server.arguments.port.is_some() {
            server.settings.read().unwrap().port.to_string()
        } else {
            window_text(port_edit)
        },
        frame_rate,
        codec,
        command_key,
        allows_other_users,
        allows_file_transfer,
        forwards_notifications,
        keeps_screen_unlocked,
        save_folder,
    };

    let result = {
        let mut settings = server.settings.write().unwrap();
        match form.validated(&settings) {
            Ok(updated) => save_settings(&mut settings, updated, &server.settings_path)
                .map_err(|error| ("settings.save_failed", error.to_string(), None)),
            Err(field) => Err(match field {
                InvalidField::Port => ("settings.invalid_port", String::new(), Some(port_edit)),
                InvalidField::FrameRate => ("settings.invalid_frame_rate", String::new(), None),
                InvalidField::Name => ("settings.invalid_name", String::new(), Some(name_edit)),
            }),
        }
    };

    match result {
        Ok(()) => {
            let (status, note) = compute_network_texts(&server);
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.status_text = status;
                    state.network_note_text = note;
                    state.saving = false;
                }
            });
            invalidate(hwnd);
            true
        }
        Err((key, detail, focus_edit)) => {
            // Keep `saving` set while the message box and the focus change run: the box takes the focus from
            // the EDIT, whose EN_KILLFOCUS would otherwise validate again and stack a second box.
            show_error(hwnd, key, &detail);
            if let Some(edit) = focus_edit {
                unsafe {
                    let _ = SetFocus(Some(edit));
                }
            }
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.saving = false;
                }
            });
            false
        }
    }
}

/// Sets the file save folder and saves; when the save fails the shown folder goes back to the stored one.
fn set_save_folder_or_revert(folder: String) {
    let previous = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let s = slot.as_mut()?;
        Some(std::mem::replace(&mut s.file_save_folder, folder))
    });
    if let Some(previous) = previous
        && !save_current()
    {
        WINDOW.with(|slot| {
            if let Some(s) = slot.borrow_mut().as_mut() {
                s.file_save_folder = previous;
            }
        });
    }
}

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

fn select_page(page: usize) {
    let current = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.page));
    if current == Some(page) {
        return;
    }
    if !save_current() {
        return;
    }
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        state.page = page;
        state.scroll = 0.0;
        state.hover = None;
        // An item of the old page must not stay focused: Space / Enter would run it from the new page.
        if !state.focus.as_ref().is_some_and(Action::is_sidebar) {
            state.focus = None;
        }
        Some(state.hwnd)
    });
    if let Some(hwnd) = hwnd {
        if page == ABOUT_PAGE {
            spawn_system_probe(hwnd);
        }
        invalidate(hwnd);
    }
}

fn act(action: Action, anchor: Option<Rect>) {
    match action.clone() {
        Action::SelectPage(index) => select_page(index),
        Action::EditName => {
            if let Some(edit) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.name_edit)) {
                unsafe {
                    let _ = SetFocus(Some(edit));
                }
            }
        }
        Action::EditPort => {
            if let Some(edit) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.port_edit)) {
                unsafe {
                    let _ = SetFocus(Some(edit));
                }
            }
        }
        Action::ToggleStartup => {
            let info = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| (s.hwnd, !s.startup_enabled)));
            if let Some((hwnd, next)) = info {
                match startup::set_enabled(next) {
                    Ok(()) => {
                        WINDOW.with(|slot| {
                            if let Some(s) = slot.borrow_mut().as_mut() {
                                s.startup_enabled = next;
                            }
                        });
                        invalidate(hwnd);
                    }
                    Err(error) => show_error(hwnd, "settings.startup_failed", &error.to_string()),
                }
            }
        }
        Action::ToggleKeepUnlocked => {
            let prev = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let s = slot.as_mut()?;
                let prev = s.keeps_screen_unlocked;
                s.keeps_screen_unlocked = !prev;
                Some((s.hwnd, prev))
            });
            if let Some((hwnd, prev)) = prev {
                if !save_current() {
                    WINDOW.with(|slot| {
                        if let Some(s) = slot.borrow_mut().as_mut() {
                            s.keeps_screen_unlocked = prev;
                        }
                    });
                }
                invalidate(hwnd);
            }
        }
        Action::CommandKeyMenu => {
            let snap = WINDOW.with(|slot| {
                let slot = slot.borrow();
                let s = slot.as_ref()?;
                let rect = anchor.or_else(|| s.focus_items.iter().find(|(_, a)| *a == action).map(|(r, _)| *r))?;
                Some((s.hwnd, s.scale, rect, s.command_key.index()))
            });
            if let Some((hwnd, scale, rect, current)) = snap {
                let items = vec![
                    text("settings.command_control", &[]),
                    text("settings.command_windows", &[]),
                    text("settings.command_split", &[]),
                ];
                if let Some(picked) = show_dropdown_menu(hwnd, scale, rect, &items, current, action) {
                    let prev = CommandKey::from_index(current);
                    WINDOW.with(|slot| {
                        if let Some(s) = slot.borrow_mut().as_mut() {
                            s.command_key = CommandKey::from_index(picked);
                        }
                    });
                    if !save_current() {
                        WINDOW.with(|slot| {
                            if let Some(s) = slot.borrow_mut().as_mut() {
                                s.command_key = prev;
                            }
                        });
                    }
                    invalidate(hwnd);
                }
            }
        }
        Action::CopyCode => {
            let snap = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| (s.hwnd, s.server.pairing_code.read().unwrap().clone())));
            if let Some((hwnd, code)) = snap {
                match tray::copy_text(hwnd, &code) {
                    Ok(()) => {
                        WINDOW.with(|slot| {
                            if let Some(s) = slot.borrow_mut().as_mut() {
                                s.copied_recently = true;
                            }
                        });
                        unsafe {
                            SetTimer(Some(hwnd), COPIED_TIMER, 1500, None);
                        }
                        invalidate(hwnd);
                    }
                    Err(error) => show_error(hwnd, "settings.copy_failed", &error.to_string()),
                }
            }
        }
        Action::ShowQr | Action::PairWithCode => {
            let snap = WINDOW.with(|slot| {
                let slot = slot.borrow();
                let s = slot.as_ref()?;
                let rect = anchor.or_else(|| s.focus_items.iter().find(|(_, a)| *a == action).map(|(r, _)| *r));
                Some((s.hwnd, s.scale, s.server.clone(), rect))
            });
            if let Some((hwnd, scale, server, rect)) = snap {
                if let Some(r) = rect {
                    let mut tl = POINT { x: (r.x * scale).round() as i32, y: (r.y * scale).round() as i32 };
                    let mut br = POINT { x: ((r.x + r.w) * scale).round() as i32, y: ((r.y + r.h) * scale).round() as i32 };
                    unsafe {
                        let _ = ClientToScreen(hwnd, &mut tl);
                        let _ = ClientToScreen(hwnd, &mut br);
                    }
                    let frame = RECT { left: tl.x, top: tl.y, right: br.x, bottom: br.y };
                    if action == Action::PairWithCode {
                        pairing_short_code::set_anchor_rect(frame);
                    } else {
                        pairing_qr::set_anchor_rect(frame);
                    }
                } else if action == Action::PairWithCode {
                    pairing_short_code::set_anchor(hwnd);
                } else {
                    pairing_qr::set_anchor(hwnd);
                }
                let opened = if action == Action::PairWithCode {
                    pairing_short_code::open(server).map_err(|error| ("pair_code.window_failed", error))
                } else {
                    pairing_qr::open(server).map_err(|error| ("pairing_qr.window_failed", error))
                };
                if let Err((key, error)) = opened {
                    show_error(hwnd, key, &error.to_string());
                }
            }
        }
        Action::NewCode => {
            let snap = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| (s.hwnd, s.server.clone())));
            if let Some((hwnd, server)) = snap {
                confirm_new_code(&server, hwnd);
                let code = server.pairing_code.read().unwrap().clone();
                WINDOW.with(|slot| {
                    if let Some(s) = slot.borrow_mut().as_mut() {
                        s.pairing_code = code;
                    }
                });
                invalidate(hwnd);
            }
        }
        Action::ToggleAllowUsers => {
            let prev = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let s = slot.as_mut()?;
                let prev = s.allows_other_users;
                s.allows_other_users = !prev;
                Some((s.hwnd, prev))
            });
            if let Some((hwnd, prev)) = prev {
                if !save_current() {
                    WINDOW.with(|slot| {
                        if let Some(s) = slot.borrow_mut().as_mut() {
                            s.allows_other_users = prev;
                        }
                    });
                }
                invalidate(hwnd);
            }
        }
        Action::ToggleAllowFiles => {
            let prev = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let s = slot.as_mut()?;
                let prev = s.allows_file_transfer;
                s.allows_file_transfer = !prev;
                Some((s.hwnd, prev))
            });
            if let Some((hwnd, prev)) = prev {
                if !save_current() {
                    WINDOW.with(|slot| {
                        if let Some(s) = slot.borrow_mut().as_mut() {
                            s.allows_file_transfer = prev;
                        }
                    });
                }
                invalidate(hwnd);
            }
        }
        Action::ChooseFolder => {
            let snap = WINDOW.with(|slot| {
                let slot = slot.borrow();
                let s = slot.as_ref()?;
                let initial = if s.file_save_folder.trim().is_empty() {
                    known_folder::downloads().to_string_lossy().into_owned()
                } else {
                    s.file_save_folder.trim().to_string()
                };
                Some((s.hwnd, initial))
            });
            if let Some((hwnd, initial)) = snap
                && let Some(folder) = pick_folder(hwnd, &initial)
            {
                let normalized = if folder == known_folder::downloads().to_string_lossy() { String::new() } else { folder };
                set_save_folder_or_revert(normalized);
                invalidate(hwnd);
            }
        }
        Action::UseDownloads => {
            if let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
                set_save_folder_or_revert(String::new());
                invalidate(hwnd);
            }
        }
        Action::ToggleForwardNotifications => {
            let prev = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let s = slot.as_mut()?;
                let prev = s.forwards_notifications;
                s.forwards_notifications = !prev;
                Some((s.hwnd, prev))
            });
            if let Some((hwnd, prev)) = prev {
                if !save_current() {
                    WINDOW.with(|slot| {
                        if let Some(s) = slot.borrow_mut().as_mut() {
                            s.forwards_notifications = prev;
                        }
                    });
                }
                invalidate(hwnd);
            }
        }
        Action::CodecMenu => {
            let snap = WINDOW.with(|slot| {
                let slot = slot.borrow();
                let s = slot.as_ref()?;
                let rect = anchor.or_else(|| s.focus_items.iter().find(|(_, a)| *a == action).map(|(r, _)| *r))?;
                Some((s.hwnd, s.scale, rect, s.codec.index()))
            });
            if let Some((hwnd, scale, rect, current)) = snap {
                let items = vec![text("settings.automatic", &[]), "HEVC".into(), "H.264".into()];
                if let Some(picked) = show_dropdown_menu(hwnd, scale, rect, &items, current, action) {
                    let prev = CodecChoice::from_index(current);
                    WINDOW.with(|slot| {
                        if let Some(s) = slot.borrow_mut().as_mut() {
                            s.codec = CodecChoice::from_index(picked);
                        }
                    });
                    if !save_current() {
                        WINDOW.with(|slot| {
                            if let Some(s) = slot.borrow_mut().as_mut() {
                                s.codec = prev;
                            }
                        });
                    }
                    invalidate(hwnd);
                }
            }
        }
        Action::FrameRateMenu => {
            let snap = WINDOW.with(|slot| {
                let slot = slot.borrow();
                let s = slot.as_ref()?;
                let rect = anchor.or_else(|| s.focus_items.iter().find(|(_, a)| *a == action).map(|(r, _)| *r))?;
                Some((s.hwnd, s.scale, rect, usize::from(s.max_frame_rate == 30)))
            });
            if let Some((hwnd, scale, rect, current)) = snap {
                let items = vec!["60 fps".into(), "30 fps".into()];
                if let Some(picked) = show_dropdown_menu(hwnd, scale, rect, &items, current, action) {
                    let prev = if current == 1 { 30 } else { 60 };
                    WINDOW.with(|slot| {
                        if let Some(s) = slot.borrow_mut().as_mut() {
                            s.max_frame_rate = if picked == 1 { 30 } else { 60 };
                        }
                    });
                    if !save_current() {
                        WINDOW.with(|slot| {
                            if let Some(s) = slot.borrow_mut().as_mut() {
                                s.max_frame_rate = prev;
                            }
                        });
                    }
                    invalidate(hwnd);
                }
            }
        }
        Action::OpenSettingsFolder => {
            let snap = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| (s.hwnd, s.server.settings_path.parent().map(|p| p.to_string_lossy().into_owned()))));
            if let Some((hwnd, Some(folder))) = snap {
                launch(hwnd, &folder, None);
            }
        }
        Action::RequestNotificationAccess => {
            if let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
                spawn_notification_access_request(hwnd);
            }
        }
        Action::OpenNotificationSettings => {
            if let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
                launch(hwnd, "ms-settings:privacy-notifications", None);
            }
        }
        Action::ToggleElevatedControl => {
            let wanted = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let s = slot.as_mut()?;
                // As it is now: a device may have connected since the last tick.
                s.elevated_control = Control::read(&s.server);
                let control = s.elevated_control.filter(|control| control.can_change() && !s.is_changing_elevated_control);
                s.is_changing_elevated_control |= control.is_some();
                Some((s.hwnd, control.map(|control| !control.is_on)))
            });
            if let Some((hwnd, is_on)) = wanted {
                if let Some(is_on) = is_on
                    && let Err(error) = elevated_control::change(hwnd, WM_ELEVATED_CONTROL, is_on)
                {
                    end_elevated_control_change();
                    show_error(hwnd, "settings.elevated_control_failed", &error.to_string());
                }
                invalidate(hwnd);
            }
        }
        Action::OpenFirewall => {
            if let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
                launch(hwnd, "control.exe", Some("/name Microsoft.WindowsFirewall"));
            }
        }
        Action::CheckForUpdates => updater::check_now(),
        Action::ToggleAutomaticUpdateChecks => {
            updater::set_checks_automatically(!updater::checks_automatically());
            if let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
                invalidate(hwnd);
            }
        }
        Action::CopySystemInfo => {
            let snap = WINDOW.with(|slot| {
                slot.borrow().as_ref().map(|s| {
                    let header = format!("DeskMelt Server {} (Protocol {})", env!("CARGO_PKG_VERSION"), dm_protocol::PROTOCOL_VERSION);
                    let rows: Vec<(String, String)> = server_system_info_rows(s).into_iter().map(|(l, v, _)| (l, v)).collect();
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

fn end_elevated_control_change() {
    WINDOW.with(|slot| {
        if let Some(s) = slot.borrow_mut().as_mut() {
            s.is_changing_elevated_control = false;
            s.elevated_control = Control::read(&s.server);
        }
    });
}

fn launch(hwnd: HWND, target: &str, parameters: Option<&str>) {
    let parameters = parameters.map(HSTRING::from);
    let result = unsafe {
        ShellExecuteW(
            Some(hwnd),
            w!("open"),
            &HSTRING::from(target),
            parameters.as_ref().map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr())),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        show_error(hwnd, "settings.open_failed", "");
    }
}

// MARK: Scrolling & Keyboard navigation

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

fn move_focus_tab(hwnd: HWND, shift: bool) {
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
        let target_hwnd = match action {
            Action::EditName => state.name_edit,
            Action::EditPort => state.port_edit,
            _ => state.hwnd,
        };
        Some((rect, action, target_hwnd))
    });
    if let Some((rect, action, target_hwnd)) = moved {
        if !action.is_sidebar() {
            reveal_rect(rect);
            // Paint now: an EDIT scrolled out of view is hidden until the next WM_PAINT shows it, and a
            // hidden window cannot take the focus.
            unsafe {
                let _ = UpdateWindow(hwnd);
            }
        }
        unsafe {
            let _ = SetFocus(Some(target_hwnd));
        }
        invalidate(hwnd);
    }
}

fn handle_key(key: u16, is_repeat: bool) -> bool {
    let focused = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|s| s.focus.clone()));
    if let Some(Action::SelectPage(index)) = focused {
        let pages = visible_pages();
        let position = pages.iter().position(|page| *page == index).unwrap_or(0);
        let next = match key {
            k if k == VK_UP.0 => Some(pages[position.saturating_sub(1)]),
            k if k == VK_DOWN.0 => Some(pages[(position + 1).min(pages.len() - 1)]),
            k if k == VK_HOME.0 => pages.first().copied(),
            k if k == VK_END.0 => pages.last().copied(),
            _ => None,
        };
        if let Some(next_page) = next {
            WINDOW.with(|slot| {
                if let Some(s) = slot.borrow_mut().as_mut() {
                    s.focus = Some(Action::SelectPage(next_page));
                    s.shows_keyboard_focus = true;
                }
            });
            select_page(next_page);
            return true;
        }
    }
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

fn close_window() {
    if save_current()
        && let Some(hwnd) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd))
    {
        unsafe {
            let _ = DestroyWindow(hwnd);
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

fn window_text(window: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(window) }.max(0) as usize;
    let mut value = vec![0u16; length + 1];
    let count = unsafe { GetWindowTextW(window, &mut value) }.max(0) as usize;
    String::from_utf16_lossy(&value[..count])
}

// MARK: Window procedure

unsafe extern "system" fn procedure(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        WM_DPICHANGED => {
            let suggested = unsafe { (lp.0 as *const RECT).as_ref() }.copied();
            apply_dpi(window, (wp.0 & 0xFFFF) as u32, suggested);
            super::tray::set_window_icons(window);
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_DWMCOMPOSITIONCHANGED => {
            queue_appearance(window);
            unsafe { DefWindowProcW(window, message, wp, lp) }
        }
        WM_REFRESH_APPEARANCE => {
            apply_appearance();
            LRESULT(0)
        }
        WM_SYSTEM_PROBE => {
            if let Some(result) = PROBE_RESULT.lock().unwrap().take() {
                WINDOW.with(|slot| {
                    if let Some(s) = slot.borrow_mut().as_mut() {
                        s.vigem_installed = Some(result.vigem_installed);
                        s.tailscale_status = Some(result.tailscale);
                        s.probe_in_flight = false;
                    }
                });
                invalidate(window);
            }
            LRESULT(0)
        }
        WM_NOTIFICATION_ACCESS => {
            if let Some(access) = NOTIFICATION_RESULT.lock().unwrap().take() {
                WINDOW.with(|slot| {
                    if let Some(s) = slot.borrow_mut().as_mut() {
                        s.notification_access = Some(access);
                    }
                });
                invalidate(window);
            }
            LRESULT(0)
        }
        WM_ELEVATED_CONTROL => {
            end_elevated_control_change();
            invalidate(window);
            if let Some(key) = elevated_control::take_failure() {
                show_error(window, key, "");
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(window, &mut ps) };
            let edits = WINDOW.with(|slot| slot.borrow_mut().as_mut().map(paint));
            let _ = unsafe { EndPaint(window, &ps) };
            if let Some((nr, pr)) = edits {
                sync_edit_children(nr, pr);
            }
            LRESULT(0)
        }
        WM_SIZE if wp.0 != SIZE_MINIMIZED as usize => {
            let (w, h) = ((lp.0 & 0xFFFF) as u32, ((lp.0 >> 16) & 0xFFFF) as u32);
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
        WM_GETMINMAXINFO => {
            if let Some((min_w, min_h, max_h)) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| (s.min_size.0, s.min_size.1, s.max_height))) {
                let info = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize = POINT { x: min_w, y: min_h };
                info.ptMaxTrackSize = POINT { x: min_w, y: max_h.max(min_h) };
            }
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let hit = unsafe { DefWindowProcW(window, message, wp, lp) };
            let hit = match hit.0 as u32 {
                HTLEFT | HTRIGHT => HTBORDER,
                HTTOPLEFT | HTTOPRIGHT => HTTOP,
                HTBOTTOMLEFT | HTBOTTOMRIGHT => HTBOTTOM,
                other => other,
            };
            LRESULT(hit as isize)
        }
        WM_COMMAND => {
            let id = wp.0 & 0xFFFF;
            let code = ((wp.0 >> 16) & 0xFFFF) as u32;
            if (id == ID_NAME_EDIT || id == ID_PORT_EDIT) && code == EN_KILLFOCUS {
                save_current();
                invalidate(window);
            } else if (id == ID_NAME_EDIT || id == ID_PORT_EDIT) && code == EN_SETFOCUS {
                invalidate(window);
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let (dark, contrast) = WINDOW.with(|slot| slot.borrow().as_ref().map_or((false, None), |s| (s.dark, s.contrast)));
            let p = appearance_palette(dark, contrast);
            let bg = color_to_colorref(p.field);
            let fg = color_to_colorref(p.text);
            let dc = HDC(wp.0 as *mut _);
            unsafe {
                SetTextColor(dc, fg);
                SetBkColor(dc, bg);
                SetDCBrushColor(dc, bg);
                LRESULT(GetStockObject(DC_BRUSH).0 as isize)
            }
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
            let (x, y) = point(lp, current_scale());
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
        WM_SETCURSOR if HWND(wp.0 as *mut _) == window && (lp.0 & 0xFFFF) == 1 => {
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
            let (x, y) = point(lp, current_scale());
            if begin_scrollbar_drag(window, x, y) {
                return LRESULT(0);
            }
            let hit = hit_at(x, y);
            // Leaving an EDIT with an invalid value: validate once here and stay put, instead of letting
            // EN_KILLFOCUS and the clicked action (a page switch saves too) each show the same error.
            let edits = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| (s.name_edit, s.port_edit)));
            let focus = unsafe { GetFocus() };
            if edits.is_some_and(|(name, port)| focus == name || focus == port) && !save_current() {
                return LRESULT(0);
            }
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
            end_scrollbar_drag(true);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            end_scrollbar_drag(false);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = f32::from((wp.0 >> 16) as i16) / 120.0;
            scroll_by(-delta * WHEEL_STEP);
            LRESULT(0)
        }
        WM_MEASUREITEM => {
            if unsafe { measure_menu(&mut *(lp.0 as *mut MEASUREITEMSTRUCT)) } {
                LRESULT(1)
            } else {
                unsafe { DefWindowProcW(window, message, wp, lp) }
            }
        }
        WM_DRAWITEM => {
            if unsafe { draw_menu(&*(lp.0 as *const DRAWITEMSTRUCT)) } {
                LRESULT(1)
            } else {
                unsafe { DefWindowProcW(window, message, wp, lp) }
            }
        }
        WM_TIMER => {
            if wp.0 == COPIED_TIMER {
                unsafe {
                    let _ = KillTimer(Some(window), COPIED_TIMER);
                }
                WINDOW.with(|slot| {
                    if let Some(s) = slot.borrow_mut().as_mut() {
                        s.copied_recently = false;
                    }
                });
                invalidate(window);
            } else if wp.0 == SYSINFO_COPIED_TIMER {
                unsafe {
                    let _ = KillTimer(Some(window), SYSINFO_COPIED_TIMER);
                }
                WINDOW.with(|slot| {
                    if let Some(s) = slot.borrow_mut().as_mut() {
                        s.sysinfo_copied = false;
                    }
                });
                invalidate(window);
            } else if wp.0 == STATUS_TIMER {
                // Before the state is borrowed: Windows delivers messages to this window while it waits for the answer (a
                // change of the focus, as when a User Account Control prompt comes up), and they need the state too.
                let is_on_permissions = WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|s| s.page == 4));
                let access = is_on_permissions.then(|| notifications::access_status().ok());
                let changed = WINDOW.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let s = slot.as_mut()?;
                    let code = s.server.pairing_code.read().unwrap().clone();
                    let (status, note) = compute_network_texts(&s.server);
                    let notif = access.unwrap_or(s.notification_access);
                    let elevated_control = if s.page == 4 { Control::read(&s.server) } else { s.elevated_control };
                    // WinSparkle checks on its own threads.
                    let last_check = updater::last_check();
                    let dirty = s.pairing_code != code
                        || s.status_text != status
                        || s.network_note_text != note
                        || s.notification_access != notif
                        || s.elevated_control != elevated_control
                        || s.last_update_check != last_check;
                    s.last_update_check = last_check;
                    s.pairing_code = code;
                    s.status_text = status;
                    s.network_note_text = note;
                    s.notification_access = notif;
                    s.elevated_control = elevated_control;
                    Some(dirty)
                });
                if changed == Some(true) {
                    invalidate(window);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            close_window();
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                let _ = KillTimer(Some(window), STATUS_TIMER);
                let _ = KillTimer(Some(window), COPIED_TIMER);
                let _ = KillTimer(Some(window), SYSINFO_COPIED_TIMER);
            }
            if let Some(state) = WINDOW.with(|slot| slot.borrow_mut().take()) {
                unsafe {
                    let _ = DeleteObject(state.edit_font.into());
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wp, lp) },
    }
}

// MARK: Shared helpers for tray_panel.rs and pairing_qr.rs

pub(super) fn scale(value: i32, dpi: u32) -> i32 {
    (value * dpi as i32 + 48) / 96
}

pub(super) fn rgb(red: u8, green: u8, blue: u8) -> COLORREF {
    COLORREF(u32::from(red) | u32::from(green) << 8 | u32::from(blue) << 16)
}

pub(super) struct Fonts {
    pub(super) body: HFONT,
    mono: HFONT,
    icons: HFONT,
}

impl Fonts {
    pub(super) fn new(dpi: u32) -> Self {
        let font = |family: PCWSTR, size| unsafe {
            CreateFontW(
                -scale(size, dpi),
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                family,
            )
        };
        Self {
            body: font(w!("Segoe UI"), 14),
            mono: font(w!("Consolas"), 15),
            icons: font(w!("Segoe MDL2 Assets"), 16),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for font in [self.body, self.mono, self.icons] {
                let _ = DeleteObject(font.into());
            }
        }
    }
}

#[allow(dead_code)]
pub(super) struct Theme {
    pub(super) dark: bool,
    pub(super) background: COLORREF,
    pub(super) card: COLORREF,
    pub(super) text: COLORREF,
    pub(super) muted: COLORREF,
    pub(super) border: COLORREF,
    pub(super) brand: COLORREF,
    pub(super) selection: COLORREF,
    pub(super) background_brush: HBRUSH,
    pub(super) card_brush: HBRUSH,
}

impl Theme {
    /// Unified palette matching the Direct2D settings window (used by `tray_panel.rs` and `pairing_qr.rs`).
    pub(super) fn new() -> Self {
        let apps_are_dark = dm_win::theme::apps_use_dark_theme();
        let mut contrast = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some((&mut contrast as *mut HIGHCONTRASTW).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        let high_contrast = contrast.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0;
        let dark = apps_are_dark && !high_contrast;
        let (background, card, text_color, muted, border, brand, selection) = if high_contrast {
            unsafe {
                (
                    COLORREF(GetSysColor(COLOR_WINDOW)),
                    COLORREF(GetSysColor(COLOR_WINDOW)),
                    COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
                    COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
                    COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
                    COLORREF(GetSysColor(COLOR_HIGHLIGHTTEXT)),
                    COLORREF(GetSysColor(COLOR_HIGHLIGHT)),
                )
            }
        } else if dark {
            (
                rgb(28, 28, 31),
                rgb(37, 37, 41),
                rgb(255, 255, 255),
                rgb(171, 171, 178),
                rgb(64, 64, 70),
                rgb(106, 142, 207),
                rgb(54, 66, 89),
            )
        } else {
            (
                rgb(243, 244, 247),
                rgb(255, 255, 255),
                rgb(23, 38, 66),
                rgb(97, 105, 117),
                rgb(220, 223, 230),
                rgb(86, 116, 185),
                rgb(214, 224, 244),
            )
        };
        unsafe {
            Self {
                dark,
                background,
                card,
                text: text_color,
                muted,
                border,
                brand,
                selection,
                background_brush: CreateSolidBrush(background),
                card_brush: CreateSolidBrush(card),
            }
        }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.background_brush.into());
            let _ = DeleteObject(self.card_brush.into());
        }
    }
}

/// A folder chosen in the system's dialog, starting at `initial`; None when cancelled.
fn pick_folder(owner: HWND, initial: &str) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        if let Ok(start) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(initial), None) {
            let _ = dialog.SetFolder(&start);
        }
        dialog.Show(Some(owner)).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let folder = name.to_string().ok();
        CoTaskMemFree(Some(name.0.cast()));
        folder
    }
}
