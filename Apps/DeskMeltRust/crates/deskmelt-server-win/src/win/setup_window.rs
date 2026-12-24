//! The Windows server's first-run setup guide (matching Mac `SetupView.swift`), drawn on a single Direct2D +
//! DirectWrite canvas using the shared palette and primitives from `settings_d2d`.
//!
//! Shows Screen Capture availability, the pairing code with copy & QR code buttons, and Launch at Login.
//! Opens automatically on first launch until "Done" is clicked (unless `--instance` or `-DMNoWelcome` is passed),
//! and can be reopened anytime from the tray panel's "Setup Guide…" button.

use std::cell::RefCell;
use std::sync::Arc;

use windows::Graphics::Capture::GraphicsCaptureSession;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1CreateFactory, ID2D1Factory1, ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    PAINTSTRUCT, GetMonitorInfoW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_RETURN,
    VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IDC_ARROW, KillTimer, LoadCursorW, MSG,
    PostMessageW, RegisterClassW, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetTimer,
    SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETTINGCHANGE, WM_SIZE,
    WM_THEMECHANGED, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU,
};
use windows::core::{HSTRING, PCWSTR, Result, w};
use windows_numerics::Matrix3x2;

use super::settings_d2d::{
    Canvas, Formats, Palette, Rect, SystemColors, WHITE, appearance_palette, high_contrast, measure_width,
    measure_wrapped_height, with_alpha,
};
use super::settings_window::show_error;
use super::{pairing_qr, pairing_short_code, startup, tray};
use crate::localization::text;
use crate::server::Server;

const CLASS_NAME: PCWSTR = w!("DeskMeltSetupGuide");
const WM_MOUSELEAVE: u32 = 0x02A3;
const REFRESH_TIMER: usize = 1;
const COPIED_TIMER: usize = 2;

const WINDOW_WIDTH: f32 = 540.0;
const PAD: f32 = 24.0;
const INNER_WIDTH: f32 = WINDOW_WIDTH - PAD * 2.0;
const STEP_INDENT: f32 = 36.0;
const BADGE_SIZE: f32 = 24.0;
const ICON_BOX: f32 = 52.0;
const BUTTON_HEIGHT: f32 = 28.0;
/// Step 2's two buttons (Pair with Code above Show QR Code) and the space between them.
const STEP2_BUTTON_GAP: f32 = 6.0;
const STEP2_BUTTONS_HEIGHT: f32 = 2.0 * BUTTON_HEIGHT + STEP2_BUTTON_GAP;
const PRIMARY_BUTTON_HEIGHT: f32 = 32.0;
const TOGGLE_W: f32 = 40.0;
const TOGGLE_H: f32 = 22.0;
const CODE_BOX_HEIGHT: f32 = 46.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    PairWithCode,
    ShowQr,
    CopyCode,
    ToggleStartup,
    Done,
}

#[derive(Clone, Copy)]
struct Hit {
    rect: Rect,
    action: Action,
}

struct State {
    hwnd: HWND,
    server: Arc<Server>,
    dpi: u32,
    dark: bool,
    high_contrast: bool,
    palette: Palette,
    factory: ID2D1Factory1,
    write: IDWriteFactory,
    formats: Formats,
    target: Option<ID2D1HwndRenderTarget>,
    capture_supported: bool,
    startup_enabled: bool,
    pairing_code: String,
    copied: bool,
    hits: Vec<Hit>,
    hover: Option<Action>,
    pressed: Option<Action>,
    focused: Option<Action>,
    qr_button_rect: Option<Rect>,
    pair_button_rect: Option<Rect>,
}

thread_local! {
    static WINDOW: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub fn open(server: Arc<Server>) -> Result<()> {
    if let Some(existing) = WINDOW.with(|slot| slot.borrow().as_ref().map(|s| s.hwnd)) {
        unsafe {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
        }
        return Ok(());
    }

    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_procedure),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };

    let factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let write: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let formats = Formats::new(&write)?;

    let mut point = POINT::default();
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) };
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
    let mut monitor_info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut monitor_info) };
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let dpi = dpi_x.max(96);

    let has_startup = server.arguments.instance.is_none();
    let content_height = measure_content_height(&write, &formats, has_startup);
    let scale = dpi as f32 / 96.0;
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let mut outer = RECT {
        left: 0,
        top: 0,
        right: (WINDOW_WIDTH * scale).round() as i32,
        bottom: (content_height * scale).round() as i32,
    };
    let _ = unsafe { AdjustWindowRectExForDpi(&mut outer, style, false, WINDOW_EX_STYLE(0), dpi) };
    let win_w = outer.right - outer.left;
    let win_h = outer.bottom - outer.top;
    let work = monitor_info.rcWork;
    let x = work.left + ((work.right - work.left - win_w) / 2).max(0);
    let y = work.top + ((work.bottom - work.top - win_h) / 2).max(0);

    let title = HSTRING::from(text("setup.title", &[]));
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            &title,
            style,
            x,
            y,
            win_w,
            win_h,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };

    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let hc = high_contrast();
    let contrast = hc.then(SystemColors::current);
    let dark = dm_win::theme::apps_use_dark_theme() && contrast.is_none();
    let palette = appearance_palette(dark, contrast);
    dm_win::theme::set_dark_title_bar(hwnd, dark);
    tray::set_window_icons(hwnd);

    let capture_supported = GraphicsCaptureSession::IsSupported().unwrap_or(false);
    let startup_enabled = if has_startup { startup::is_enabled().unwrap_or(false) } else { false };
    let pairing_code = server.pairing_code.read().unwrap().clone();

    WINDOW.with(|slot| {
        *slot.borrow_mut() = Some(State {
            hwnd,
            server,
            dpi,
            dark,
            high_contrast: hc,
            palette,
            factory,
            write,
            formats,
            target: None,
            capture_supported,
            startup_enabled,
            pairing_code,
            copied: false,
            hits: Vec::new(),
            hover: None,
            pressed: None,
            focused: None,
            qr_button_rect: None,
            pair_button_rect: None,
        });
    });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        SetTimer(Some(hwnd), REFRESH_TIMER, 2000, None);
    }
    Ok(())
}

pub fn translate_message(_message: &MSG) -> bool {
    false
}

fn scale_of(dpi: u32) -> f32 {
    dpi.max(96) as f32 / 96.0
}

/// One width for step 2's two buttons, fitting the longer label.
fn step2_button_width(write: &IDWriteFactory, f: &Formats) -> f32 {
    let label = |key| measure_width(write, &f.button, &text(key, &[]));
    (label("setup.show_qr").max(label("setup.pair_with_code")) + 28.0).max(112.0)
}

fn measure_content_height(write: &IDWriteFactory, f: &Formats, has_startup: bool) -> f32 {
    let mut y = PAD;

    // Header: 52px icon + title + subtitle
    let header_text_w = INNER_WIDTH - ICON_BOX - 14.0;
    let sub_h = measure_wrapped_height(write, &f.note, &text("setup.subtitle", &[]), header_text_w);
    y += ICON_BOX.max(26.0 + 4.0 + sub_h) + 22.0;

    // Step 1: Screen Capture
    let status_w = measure_width(write, &f.status_right, &text("settings.available", &[]))
        .max(measure_width(write, &f.status_right, &text("settings.unavailable", &[])))
        + 12.0;
    let s1_w = INNER_WIDTH - STEP_INDENT - status_w - 12.0;
    let s1_note = measure_wrapped_height(write, &f.note, &text("settings.capture_note", &[]), s1_w);
    y += (20.0 + 3.0 + s1_note).max(BADGE_SIZE) + 18.0;

    // Step 2: Add This PC + Pair with Code / Show QR buttons + pairing code highlight card
    let qr_w = step2_button_width(write, f);
    let s2_w = INNER_WIDTH - STEP_INDENT - qr_w - 12.0;
    let s2_note = measure_wrapped_height(write, &f.note, &text("setup.add_pc_note", &[]), s2_w);
    y += (20.0 + 3.0 + s2_note).max(STEP2_BUTTONS_HEIGHT) + 10.0;
    y += CODE_BOX_HEIGHT + 18.0;

    // Step 3: Launch at Login (default instance only)
    if has_startup {
        let s3_w = INNER_WIDTH - STEP_INDENT - TOGGLE_W - 16.0;
        let s3_note = measure_wrapped_height(write, &f.note, &text("setup.startup_note", &[]), s3_w);
        y += (20.0 + 3.0 + s3_note).max(BADGE_SIZE) + 20.0;
    }

    // Divider + Footer
    let done_w = (measure_width(write, &f.button_semibold, &text("setup.done", &[])) + 36.0).max(88.0);
    let footer_w = INNER_WIDTH - done_w - 16.0;
    let footer_h = measure_wrapped_height(write, &f.note, &text("setup.footer", &[]), footer_w);
    y += 1.0 + 16.0 + footer_h.max(PRIMARY_BUTTON_HEIGHT) + PAD;
    y.ceil()
}

fn ensure_target(state: &mut State) -> Option<ID2D1HwndRenderTarget> {
    if let Some(target) = &state.target {
        return Some(target.clone());
    }
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(state.hwnd, &mut client);
    }
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        // The same format as every other D2D window here: with ALPHA_MODE_IGNORE the text (ClearType) drew nothing on
        // a Windows VM on VMware while the shapes did (2026-12-06).
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
        hwnd: state.hwnd,
        pixelSize: D2D_SIZE_U { width: client.right.max(1) as u32, height: client.bottom.max(1) as u32 },
        presentOptions: D2D1_PRESENT_OPTIONS_NONE,
    };
    let target = unsafe { state.factory.CreateHwndRenderTarget(&props, &hwnd_props) }.ok()?;
    state.target = Some(target.clone());
    Some(target)
}

fn paint(state: &mut State) {
    let Some(target) = ensure_target(state) else { return };
    let scale = scale_of(state.dpi);
    let mut hits = Vec::new();
    let qr_rect;
    let pair_rect;

    unsafe {
        target.BeginDraw();
        target.SetTransform(&Matrix3x2::scale(scale, scale));
        target.Clear(Some(&state.palette.background));
    }

    {
        let c = Canvas::new(
            &target,
            &state.factory,
            &state.write,
            &state.formats,
            state.palette,
            state.dark,
            state.high_contrast,
        );
        let p = state.palette;
        let f = &state.formats;
        let w = &state.write;

        let mut y = PAD;

        // --- Header ---
        let icon_rect = Rect::new(PAD, y, ICON_BOX, ICON_BOX);
        c.fill_rounded(icon_rect, 12.0, p.brand);
        draw_window_glyph(&c, icon_rect, WHITE);

        let header_x = PAD + ICON_BOX + 14.0;
        let header_w = INNER_WIDTH - ICON_BOX - 14.0;
        let title_str = text("setup.title", &[]);
        let sub_str = text("setup.subtitle", &[]);
        let sub_h = measure_wrapped_height(w, &f.note, &sub_str, header_w);
        c.text(&title_str, Rect::new(header_x, y + 1.0, header_w, 26.0), &f.title, p.text);
        c.text(&sub_str, Rect::new(header_x, y + 30.0, header_w, sub_h + 2.0), &f.note, p.secondary);
        y += ICON_BOX.max(26.0 + 4.0 + sub_h) + 22.0;

        // Shared status width for Steps 1 and 2
        let available_text = text("settings.available", &[]);
        let unavailable_text = text("settings.unavailable", &[]);
        let status_w = measure_width(w, &f.status_right, &available_text)
            .max(measure_width(w, &f.status_right, &unavailable_text))
            + 12.0;

        // --- Step 1: Screen Capture ---
        draw_step_badge(&c, PAD, y + 1.0, "1", Some(state.capture_supported));
        let s1_w = INNER_WIDTH - STEP_INDENT - status_w - 12.0;
        let s1_title = text("settings.capture", &[]);
        let s1_note = text("settings.capture_note", &[]);
        let s1_note_h = measure_wrapped_height(w, &f.note, &s1_note, s1_w);
        c.text(&s1_title, Rect::new(PAD + STEP_INDENT, y, s1_w, 20.0), &f.heading, p.text);
        c.text(&s1_note, Rect::new(PAD + STEP_INDENT, y + 23.0, s1_w, s1_note_h + 2.0), &f.note, p.secondary);
        let status_rect = Rect::new(PAD + INNER_WIDTH - status_w, y, status_w, 24.0);
        if state.capture_supported {
            c.text(&available_text, status_rect, &f.status_right, p.success);
        } else {
            c.text(&unavailable_text, status_rect, &f.status_right, p.secondary);
        }
        y += (20.0 + 3.0 + s1_note_h).max(BADGE_SIZE) + 18.0;

        // --- Step 2: Add This PC + Show QR + Pairing Code box ---
        draw_step_badge(&c, PAD, y + 1.0, "2", None);
        let qr_label = text("setup.show_qr", &[]);
        let pair_label = text("setup.pair_with_code", &[]);
        let qr_w = step2_button_width(w, f);
        let s2_w = INNER_WIDTH - STEP_INDENT - qr_w - 12.0;
        let s2_title = text("setup.add_pc", &[]);
        let s2_note = text("setup.add_pc_note", &[]);
        let s2_note_h = measure_wrapped_height(w, &f.note, &s2_note, s2_w);
        c.text(&s2_title, Rect::new(PAD + STEP_INDENT, y, s2_w, 20.0), &f.heading, p.text);
        c.text(&s2_note, Rect::new(PAD + STEP_INDENT, y + 23.0, s2_w, s2_note_h + 2.0), &f.note, p.secondary);

        // The six digits first (G-94), as the step's note says.
        let pair_btn = Rect::new(PAD + INNER_WIDTH - qr_w, y, qr_w, BUTTON_HEIGHT);
        draw_button(
            &c,
            pair_btn,
            &pair_label,
            state.hover == Some(Action::PairWithCode),
            state.pressed == Some(Action::PairWithCode),
            state.focused == Some(Action::PairWithCode),
            false,
        );
        hits.push(Hit { rect: pair_btn, action: Action::PairWithCode });
        pair_rect = Some(pair_btn);
        let qr_btn = Rect::new(PAD + INNER_WIDTH - qr_w, y + BUTTON_HEIGHT + STEP2_BUTTON_GAP, qr_w, BUTTON_HEIGHT);
        draw_button(
            &c,
            qr_btn,
            &qr_label,
            state.hover == Some(Action::ShowQr),
            state.pressed == Some(Action::ShowQr),
            state.focused == Some(Action::ShowQr),
            false,
        );
        hits.push(Hit { rect: qr_btn, action: Action::ShowQr });
        qr_rect = Some(qr_btn);
        y += (20.0 + 3.0 + s2_note_h).max(STEP2_BUTTONS_HEIGHT) + 10.0;

        // Pairing code highlight card (matching Mac's DeskMeltTheme.brandLight rounded card)
        let code_box = Rect::new(PAD + STEP_INDENT, y, INNER_WIDTH - STEP_INDENT, CODE_BOX_HEIGHT);
        let code_bg = if state.high_contrast {
            p.field
        } else {
            with_alpha(p.brand, if state.dark { 0.16 } else { 0.11 })
        };
        let code_border = if state.high_contrast {
            p.border
        } else {
            with_alpha(p.brand, if state.dark { 0.34 } else { 0.28 })
        };
        c.fill_rounded(code_box, 10.0, code_bg);
        c.outline_rounded(code_box, 10.0, code_border, 1.0);
        let copy_btn_size = 32.0;
        let copy_btn = Rect::new(
            code_box.x + code_box.w - copy_btn_size - 7.0,
            code_box.y + (CODE_BOX_HEIGHT - copy_btn_size) / 2.0,
            copy_btn_size,
            copy_btn_size,
        );
        // Center the code nicely across the box while keeping room for the copy button.
        let code_text_rect = Rect::new(code_box.x + 12.0, code_box.y, code_box.w - copy_btn_size - 24.0, CODE_BOX_HEIGHT);
        c.text(&state.pairing_code, code_text_rect, &f.code_center, p.text);
        let copy_hovered = state.hover == Some(Action::CopyCode);
        let copy_pressed = state.pressed == Some(Action::CopyCode);
        if copy_hovered || copy_pressed {
            c.fill_rounded(copy_btn, 6.0, if copy_pressed { p.selection } else { p.hover });
        }
        if state.focused == Some(Action::CopyCode) {
            c.outline_rounded(copy_btn.inset(-1.0), 7.0, p.brand, 1.5);
        }
        let copy_glyph = if state.copied { "\u{E73E}" } else { "\u{E8C8}" };
        let copy_color = if state.copied { p.success } else { p.text };
        c.text(copy_glyph, copy_btn, &f.icon, copy_color);
        hits.push(Hit { rect: copy_btn, action: Action::CopyCode });
        y += CODE_BOX_HEIGHT + 18.0;

        // --- Step 3: Launch at Login (default instance only) ---
        if state.server.arguments.instance.is_none() {
            draw_step_badge(&c, PAD, y + 1.0, "3", None);
            let s3_w = INNER_WIDTH - STEP_INDENT - TOGGLE_W - 16.0;
            let s3_title = text("settings.startup", &[]);
            let s3_note = text("setup.startup_note", &[]);
            let s3_note_h = measure_wrapped_height(w, &f.note, &s3_note, s3_w);
            c.text(&s3_title, Rect::new(PAD + STEP_INDENT, y, s3_w, 20.0), &f.heading, p.text);
            c.text(&s3_note, Rect::new(PAD + STEP_INDENT, y + 23.0, s3_w, s3_note_h + 2.0), &f.note, p.secondary);

            let toggle_rect = Rect::new(PAD + INNER_WIDTH - TOGGLE_W, y + 4.0, TOGGLE_W, TOGGLE_H);
            draw_toggle(
                &c,
                toggle_rect,
                state.startup_enabled,
                state.hover == Some(Action::ToggleStartup),
                state.focused == Some(Action::ToggleStartup),
            );
            hits.push(Hit { rect: toggle_rect, action: Action::ToggleStartup });
            y += (20.0 + 3.0 + s3_note_h).max(BADGE_SIZE) + 20.0;
        }

        // --- Divider + Footer ---
        c.fill_rect(Rect::new(PAD, y, INNER_WIDTH, 1.0), p.divider);
        y += 17.0;

        let done_label = text("setup.done", &[]);
        let done_w = (measure_width(w, &f.button_semibold, &done_label) + 36.0).max(88.0);
        let footer_w = INNER_WIDTH - done_w - 16.0;
        let footer_text = text("setup.footer", &[]);
        let footer_h = measure_wrapped_height(w, &f.note, &footer_text, footer_w);
        let row_h = footer_h.max(PRIMARY_BUTTON_HEIGHT);
        c.text(&footer_text, Rect::new(PAD, y + (row_h - footer_h) / 2.0, footer_w, footer_h + 2.0), &f.note, p.secondary);

        let done_rect = Rect::new(PAD + INNER_WIDTH - done_w, y + (row_h - PRIMARY_BUTTON_HEIGHT) / 2.0, done_w, PRIMARY_BUTTON_HEIGHT);
        draw_button(
            &c,
            done_rect,
            &done_label,
            state.hover == Some(Action::Done),
            state.pressed == Some(Action::Done),
            state.focused == Some(Action::Done),
            true,
        );
        hits.push(Hit { rect: done_rect, action: Action::Done });
    }

    if let Err(error) = unsafe { target.EndDraw(None, None) } {
        // The target is gone (a GPU reset, a display change): this paint drew nothing, so paint again with a new one.
        crate::log!("setup guide EndDraw failed ({error}); recreating target");
        state.target = None;
        invalidate(state.hwnd);
    }
    state.hits = hits;
    state.qr_button_rect = qr_rect;
    state.pair_button_rect = pair_rect;
}

/// Draws a crisp overlapping-windows glyph inside the brand header icon, matching Mac `rectangle.on.rectangle`.
fn draw_window_glyph(c: &Canvas, box_rect: Rect, col: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F) {
    let back = Rect::new(box_rect.x + 11.0, box_rect.y + 13.0, 21.0, 16.0);
    let front = Rect::new(box_rect.x + 20.0, box_rect.y + 22.0, 21.0, 16.0);
    c.outline_rounded(back, 3.0, with_alpha(col, 0.78), 2.0);
    c.fill_rounded(front, 3.0, c.palette.brand);
    c.outline_rounded(front, 3.0, col, 2.2);
}

fn draw_step_badge(c: &Canvas, x: f32, y: f32, number: &str, done: Option<bool>) {
    let r = BADGE_SIZE / 2.0;
    let is_done = done == Some(true);
    let fill = if is_done { c.palette.success } else { c.palette.brand };
    c.dot(x + r, y + r, r, fill);
    let rect = Rect::new(x, y, BADGE_SIZE, BADGE_SIZE);
    if is_done {
        c.checkmark(rect.inset(4.0), WHITE);
    } else {
        c.text(number, rect, &c.formats.badge, WHITE);
    }
}

fn draw_button(c: &Canvas, rect: Rect, label: &str, hovered: bool, pressed: bool, focused: bool, primary: bool) {
    let p = c.palette;
    let (bg, border, text_color) = if primary {
        let fill = if pressed {
            with_alpha(p.brand, 0.80)
        } else if hovered {
            with_alpha(p.brand, 0.90)
        } else {
            p.brand
        };
        (fill, fill, p.button_text)
    } else {
        let fill = if pressed {
            p.selection
        } else if hovered {
            p.field_hover
        } else {
            p.field
        };
        (fill, p.border, p.text)
    };
    c.fill_rounded(rect, 6.0, bg);
    if !primary || c.high_contrast {
        c.outline_rounded(rect, 6.0, border, 1.0);
    }
    if focused {
        c.outline_rounded(rect.inset(-1.5), 7.5, p.brand, 1.5);
    }
    let fmt = if primary { &c.formats.button_semibold } else { &c.formats.button };
    c.text(label, rect, fmt, text_color);
}

fn draw_toggle(c: &Canvas, rect: Rect, checked: bool, hovered: bool, focused: bool) {
    let p = c.palette;
    let r = rect.h / 2.0;
    let track = if checked {
        p.brand
    } else if hovered {
        p.field_hover
    } else {
        p.field
    };
    c.fill_rounded(rect, r, track);
    if !checked || c.high_contrast {
        c.outline_rounded(rect, r, if checked { p.brand } else { p.border }, 1.0);
    }
    if focused {
        c.outline_rounded(rect.inset(-2.0), r + 2.0, p.brand, 1.5);
    }
    let knob_r = (rect.h - 6.0) / 2.0;
    let cx = if checked { rect.x + rect.w - r } else { rect.x + r };
    let cy = rect.y + r;
    c.dot(cx, cy, knob_r, if checked { WHITE } else { p.secondary });
}

fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn hit_at(state: &State, x_dip: f32, y_dip: f32) -> Option<Action> {
    state.hits.iter().rev().find(|hit| hit.rect.contains(x_dip, y_dip)).map(|hit| hit.action)
}

fn perform_action(action: Action) {
    let snap = WINDOW.with(|slot| {
        let s = slot.borrow();
        let state = s.as_ref()?;
        Some((
            state.hwnd,
            state.server.clone(),
            state.dpi,
            state.pairing_code.clone(),
            state.startup_enabled,
            state.qr_button_rect,
            state.pair_button_rect,
        ))
    });
    let Some((hwnd, server, dpi, code, startup_enabled, qr_rect, pair_rect)) = snap else { return };

    match action {
        Action::ShowQr | Action::PairWithCode => {
            let is_pair = action == Action::PairWithCode;
            if let Some(rect) = if is_pair { pair_rect } else { qr_rect } {
                let scale = scale_of(dpi);
                let mut top_left = POINT { x: (rect.x * scale).round() as i32, y: (rect.y * scale).round() as i32 };
                let mut bottom_right = POINT {
                    x: ((rect.x + rect.w) * scale).round() as i32,
                    y: ((rect.y + rect.h) * scale).round() as i32,
                };
                unsafe {
                    let _ = ClientToScreen(hwnd, &mut top_left);
                    let _ = ClientToScreen(hwnd, &mut bottom_right);
                }
                let frame = RECT { left: top_left.x, top: top_left.y, right: bottom_right.x, bottom: bottom_right.y };
                if is_pair {
                    pairing_short_code::set_anchor_rect(frame);
                } else {
                    pairing_qr::set_anchor_rect(frame);
                }
            }
            let opened = if is_pair {
                pairing_short_code::open(server).map_err(|error| ("pair_code.window_failed", error))
            } else {
                pairing_qr::open(server).map_err(|error| ("pairing_qr.window_failed", error))
            };
            if let Err((key, error)) = opened {
                show_error(hwnd, key, &error.to_string());
            }
        }
        Action::CopyCode => match tray::copy_text(hwnd, &code) {
            Ok(()) => {
                WINDOW.with(|slot| {
                    if let Some(state) = slot.borrow_mut().as_mut() {
                        state.copied = true;
                    }
                });
                unsafe {
                    SetTimer(Some(hwnd), COPIED_TIMER, 1500, None);
                }
                invalidate(hwnd);
            }
            Err(error) => show_error(hwnd, "settings.copy_failed", &error.to_string()),
        },
        Action::ToggleStartup => {
            let next = !startup_enabled;
            match startup::set_enabled(next) {
                Ok(()) => {
                    WINDOW.with(|slot| {
                        if let Some(state) = slot.borrow_mut().as_mut() {
                            state.startup_enabled = next;
                        }
                    });
                    invalidate(hwnd);
                }
                Err(error) => show_error(hwnd, "settings.startup_failed", &error.to_string()),
            }
        }
        Action::Done => {
            if let Err(error) = server.set_has_completed_setup(true) {
                show_error(hwnd, "settings.save_failed", &error.to_string());
                return;
            }
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn cycle_focus(reverse: bool) {
    let hwnd = WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let state = slot.as_mut()?;
        if state.hits.is_empty() {
            return None;
        }
        let len = state.hits.len();
        let next = match state.focused.and_then(|cur| state.hits.iter().position(|h| h.action == cur)) {
            Some(index) => {
                if reverse {
                    (index + len - 1) % len
                } else {
                    (index + 1) % len
                }
            }
            None => {
                if reverse {
                    len - 1
                } else {
                    0
                }
            }
        };
        state.focused = Some(state.hits[next].action);
        Some(state.hwnd)
    });
    if let Some(hwnd) = hwnd {
        invalidate(hwnd);
    }
}

unsafe extern "system" fn window_procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                BeginPaint(hwnd, &mut ps);
            }
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    paint(state);
                }
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let w = (lp.0 & 0xFFFF) as u32;
            let h = ((lp.0 >> 16) & 0xFFFF) as u32;
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut()
                    && let Some(target) = &state.target
                    && unsafe { target.Resize(&D2D_SIZE_U { width: w.max(1), height: h.max(1) }) }.is_err()
                {
                    state.target = None;
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            let suggested = unsafe { &*(lp.0 as *const RECT) };
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.dpi = dpi.max(96);
                    state.target = None;
                }
            });
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            tray::set_window_icons(hwnd);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            let hc = high_contrast();
            let contrast = hc.then(SystemColors::current);
            let dark = dm_win::theme::apps_use_dark_theme() && contrast.is_none();
            dm_win::theme::set_dark_title_bar(hwnd, dark);
            WINDOW.with(|slot| {
                if let Some(state) = slot.borrow_mut().as_mut() {
                    state.dark = dark;
                    state.high_contrast = hc;
                    state.palette = appearance_palette(dark, contrast);
                }
            });
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 as i16) as f32;
            let y = ((lp.0 >> 16) as i16) as f32;
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut track) };
            let changed = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let Some(state) = slot.as_mut() else { return false };
                let scale = scale_of(state.dpi);
                let next = hit_at(state, x / scale, y / scale);
                if state.hover != next {
                    state.hover = next;
                    true
                } else {
                    false
                }
            });
            if changed {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let changed = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let Some(state) = slot.as_mut() else { return false };
                state.hover.take().is_some()
            });
            if changed {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lp.0 as i16) as f32;
            let y = ((lp.0 >> 16) as i16) as f32;
            let pressed = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let state = slot.as_mut()?;
                let scale = scale_of(state.dpi);
                let hit = hit_at(state, x / scale, y / scale);
                state.pressed = hit;
                state.focused = hit;
                hit
            });
            if pressed.is_some() {
                unsafe {
                    SetCapture(hwnd);
                }
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lp.0 as i16) as f32;
            let y = ((lp.0 >> 16) as i16) as f32;
            let (was_pressed, action) = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                let Some(state) = slot.as_mut() else { return (false, None) };
                let scale = scale_of(state.dpi);
                let target = hit_at(state, x / scale, y / scale);
                let pressed = state.pressed.take();
                let matched = if pressed.is_some() && pressed == target { pressed } else { None };
                (pressed.is_some(), matched)
            });
            // Release after taking `state.pressed`: ReleaseCapture synchronously sends WM_CAPTURECHANGED.
            if was_pressed {
                let _ = unsafe { ReleaseCapture() };
            }
            invalidate(hwnd);
            if let Some(action) = action {
                perform_action(action);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let changed = WINDOW.with(|slot| {
                let mut slot = slot.borrow_mut();
                slot.as_mut().is_some_and(|s| s.pressed.take().is_some())
            });
            if changed {
                invalidate(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                let _ = unsafe { DestroyWindow(hwnd) };
                return LRESULT(0);
            }
            if vk == VK_TAB.0 {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                cycle_focus(shift);
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                let action = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|s| s.focused)).unwrap_or(Action::Done);
                perform_action(action);
                return LRESULT(0);
            }
            if vk == VK_SPACE.0 {
                if let Some(action) = WINDOW.with(|slot| slot.borrow().as_ref().and_then(|s| s.focused)) {
                    perform_action(action);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_TIMER => {
            match wp.0 {
                REFRESH_TIMER => {
                    let changed = WINDOW.with(|slot| {
                        let mut slot = slot.borrow_mut();
                        let Some(state) = slot.as_mut() else { return false };
                        let capture = GraphicsCaptureSession::IsSupported().unwrap_or(false);
                        let code = state.server.pairing_code.read().unwrap().clone();
                        let launch = if state.server.arguments.instance.is_none() {
                            startup::is_enabled().unwrap_or(state.startup_enabled)
                        } else {
                            false
                        };
                        let dirty = state.capture_supported != capture
                            || state.pairing_code != code
                            || state.startup_enabled != launch;
                        state.capture_supported = capture;
                        state.pairing_code = code;
                        state.startup_enabled = launch;
                        dirty
                    });
                    if changed {
                        invalidate(hwnd);
                    }
                }
                COPIED_TIMER => {
                    let _ = unsafe { KillTimer(Some(hwnd), COPIED_TIMER) };
                    WINDOW.with(|slot| {
                        if let Some(state) = slot.borrow_mut().as_mut() {
                            state.copied = false;
                        }
                    });
                    invalidate(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), REFRESH_TIMER) };
            let _ = unsafe { KillTimer(Some(hwnd), COPIED_TIMER) };
            WINDOW.with(|slot| {
                *slot.borrow_mut() = None;
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
