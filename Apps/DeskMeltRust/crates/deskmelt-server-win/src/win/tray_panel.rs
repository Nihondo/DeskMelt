//! The tray panel (the Mac server's menu bar panel, `ServerPanelView`): a small popup next to the notification-area
//! icon with the server's name and state, the pairing code (copy, QR code), Settings and Quit. It replaces the plain
//! context menu. The window exists only while it is shown: it closes when it loses the focus, on Escape and after
//! Settings, QR code or Quit. It shows the pairing code but is not kept out of screen capture (decided 2026-11-01,
//! `docs/done/windows-wise-token.md` §18.3: a connected client already knows the code). Everything belongs to
//! the tray's UI thread. The buttons are real (owner-drawn) `BUTTON` children, so that Tab, Enter and the screen reader
//! work.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED, SetWindowTheme};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, MDT_EFFECTIVE_DPI, GetDpiForMonitor};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{
    DefSubclassProc, NOTIFYICONIDENTIFIER, SetWindowSubclass, Shell_NotifyIconGetRect,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use super::{pairing_qr, pairing_short_code};
use super::settings_window::{Theme, rgb, scale, show_error};
use super::tray::{self, PAIR_WITH_CODE, QUIT, SETTINGS, SETUP_GUIDE, SHOW_QR};
use crate::localization::text;
use crate::panel_layout::{Area, place};
use crate::server::Server;

// Layout in 96-dpi units.
const WIDTH: i32 = 360;
const HEIGHT: i32 = 246;
const PAD: i32 = 16;
const GAP: i32 = 12;
const ICON: i32 = 40;
const TEXT_X: i32 = PAD + ICON + 12;
const NAME_TOP: i32 = PAD;
const NAME_HEIGHT: i32 = 22;
const STATUS_TOP: i32 = NAME_TOP + NAME_HEIGHT;
const STATUS_HEIGHT: i32 = 18;
const LABEL_TOP: i32 = 76;
const LABEL_HEIGHT: i32 = 16;
const CARD_TOP: i32 = LABEL_TOP + LABEL_HEIGHT + 6;
const CARD_HEIGHT: i32 = 48;
const CARD_BOTTOM: i32 = CARD_TOP + CARD_HEIGHT;
const BUTTON_SIZE: i32 = 32;
const UNLOCK_TOP: i32 = CARD_BOTTOM + 12;
const DIVIDER: i32 = UNLOCK_TOP + BUTTON_SIZE + 8;
const FOOTER_TOP: i32 = DIVIDER + 8;

// Keep IDOK/IDCANCEL free for the dialog manager's Enter/Escape commands.
const COPY: u16 = 101;
const QR: u16 = 102;
const SETTINGS_BUTTON: u16 = 103;
const QUIT_BUTTON: u16 = 104;
const KEEP_UNLOCKED: u16 = 105;
const SETUP_BUTTON: u16 = 106;
const PAIR: u16 = 107;
const BUTTONS: [u16; 7] = [COPY, QR, PAIR, KEEP_UNLOCKED, SETTINGS_BUTTON, SETUP_BUTTON, QUIT_BUTTON];

/// `WM_MOUSELEAVE`, which the `windows` crate does not define.
const WM_MOUSELEAVE: u32 = 0x02A3;
const REFRESH_TIMER: usize = 1;
const COPIED_TIMER: usize = 2;
/// A click on the icon while the panel is open first takes the focus away (which closes the panel) and then arrives as
/// a click; within this time it only closes.
const REOPEN_DELAY: Duration = Duration::from_millis(500);

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    static CLOSED_AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// What the panel shows of the server, read again every second.
#[derive(Clone, PartialEq)]
struct Snapshot {
    name: String,
    port: u16,
    /// Why the port is not listened on, if it is not.
    listen_error: Option<String>,
    clients: usize,
    code: String,
    keeps_unlocked: bool,
}

impl Snapshot {
    fn read(server: &Server) -> Self {
        Self {
            name: server.name(),
            port: server.port(),
            listen_error: server.listen_error(),
            clients: server.client_count(),
            code: server.pairing_code.read().unwrap().clone(),
            keeps_unlocked: server.settings.read().unwrap().keeps_screen_unlocked,
        }
    }
}

struct Fonts {
    name: HFONT,
    body: HFONT,
    caption: HFONT,
    code: HFONT,
    glyphs: HFONT,
}

impl Fonts {
    fn new(dpi: u32) -> Self {
        let font = |family: PCWSTR, size: i32, weight: i32| unsafe {
            CreateFontW(
                -scale(size, dpi),
                0,
                0,
                0,
                weight,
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
            name: font(w!("Segoe UI"), 16, FW_SEMIBOLD.0 as i32),
            body: font(w!("Segoe UI"), 13, FW_NORMAL.0 as i32),
            caption: font(w!("Segoe UI"), 11, FW_SEMIBOLD.0 as i32),
            code: font(w!("Cascadia Mono"), 16, FW_MEDIUM.0 as i32),
            glyphs: font(w!("Segoe Fluent Icons"), 16, FW_NORMAL.0 as i32),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for font in [self.name, self.body, self.caption, self.code, self.glyphs] {
                let _ = DeleteObject(font.into());
            }
        }
    }
}

struct State {
    server: Arc<Server>,
    /// The tray's hidden window, which receives the commands and owns the error boxes.
    tray: HWND,
    window: HWND,
    dpi: u32,
    snapshot: RefCell<Snapshot>,
    is_copied: Cell<bool>,
    hovered: Cell<u16>,
    theme: Theme,
    fonts: Fonts,
    icon: HICON,
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.icon) };
    }
}

fn state<'a>(window: HWND) -> Option<&'a State> {
    let pointer = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const State;
    unsafe { pointer.as_ref() }
}

/// Opens the panel next to the icon, or closes it when it is open. A click that only dismissed the panel (it had
/// the focus until the click) does not open it again.
pub fn toggle(server: Option<Arc<Server>>, tray: HWND) {
    if let Some(window) = WINDOW.get() {
        unsafe {
            let _ = DestroyWindow(window);
        }
        return;
    }
    if CLOSED_AT.get().is_some_and(|closed| closed.elapsed() < REOPEN_DELAY) {
        return;
    }
    let Some(server) = server else { return };
    let anchor = icon_area(tray);
    if let Err(error) = open(server, tray, anchor) {
        show_error(tray, "tray_panel.window_failed", &error.to_string());
    }
}

/// The icon's rectangle on the screen, or a small one at the pointer when the shell does not say.
fn icon_area(tray: HWND) -> Area {
    let identifier = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: tray,
        uID: 1,
        ..Default::default()
    };
    if let Ok(frame) = unsafe { Shell_NotifyIconGetRect(&identifier) }
        && frame.right > frame.left
    {
        return Area { left: frame.left, top: frame.top, right: frame.right, bottom: frame.bottom };
    }
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    Area { left: point.x, top: point.y, right: point.x + 1, bottom: point.y + 1 }
}

/// Makes the panel for the icon at `anchor`. `tray` is the window that gets the commands (and may be null in a
/// preview, where nothing is posted).
pub fn open(server: Arc<Server>, tray: HWND, anchor: Area) -> Result<()> {
    open_with_visibility(server, tray, anchor, true)
}

fn open_with_visibility(server: Arc<Server>, tray: HWND, anchor: Area, is_visible: bool) -> Result<()> {
    if WINDOW.get().is_some() {
        return Ok(());
    }
    let center = POINT { x: anchor.center_x(), y: anchor.center_y() };
    let monitor = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    let work = Area {
        left: info.rcWork.left,
        top: info.rcWork.top,
        right: info.rcWork.right,
        bottom: info.rcWork.bottom,
    };
    let (mut dpi_x, mut dpi_y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let dpi = dpi_x.max(96);
    let (width, height) = (scale(WIDTH, dpi), scale(HEIGHT, dpi));
    let (x, y) = place(anchor, width, height, work, scale(GAP, dpi));

    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        style: CS_DROPSHADOW,
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        lpszClassName: w!("DeskMeltTrayPanel"),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("DeskMeltTrayPanel"),
            &HSTRING::from("DeskMelt Server"),
            WS_POPUP | WS_CLIPCHILDREN,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    let state = Box::new(State {
        snapshot: RefCell::new(Snapshot::read(&server)),
        server,
        tray,
        window,
        dpi,
        is_copied: Cell::new(false),
        hovered: Cell::new(0),
        theme: Theme::new(),
        fonts: Fonts::new(dpi),
        icon: tray::icon_of_size(scale(ICON, dpi) as u32),
    });
    let pointer = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, pointer as isize);
    }
    if let Err(error) = unsafe { &*pointer }.build() {
        unsafe {
            let _ = DestroyWindow(window);
        }
        return Err(error);
    }
    WINDOW.set(Some(window));
    unsafe {
        let corners: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corners as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            size_of_val(&corners) as u32,
        );
        dm_win::theme::set_dark_title_bar(window, (&*pointer).theme.dark);
        if is_visible {
            let _ = ShowWindow(window, SW_SHOW);
            let _ = SetForegroundWindow(window);
            SetTimer(Some(window), REFRESH_TIMER, 1000, None);
        }
    }
    Ok(())
}

/// Tab, Enter and Escape for the open panel.
pub fn translate_message(message: &MSG) -> bool {
    WINDOW.get().is_some_and(|window| unsafe { IsDialogMessageW(window, message).as_bool() })
}

impl State {
    fn u(&self, value: i32) -> i32 {
        scale(value, self.dpi)
    }

    /// The rectangle of a button in client pixels.
    fn button_frame(&self, id: u16) -> RECT {
        let card_right = WIDTH - PAD;
        let (left, top, width) = match id {
            // Copy, QR code, six digits: the order of the Mac server's panel.
            COPY => (card_right - 8 - 3 * BUTTON_SIZE - 8, CARD_TOP + 8, BUTTON_SIZE),
            QR => (card_right - 8 - 2 * BUTTON_SIZE - 4, CARD_TOP + 8, BUTTON_SIZE),
            PAIR => (card_right - 8 - BUTTON_SIZE, CARD_TOP + 8, BUTTON_SIZE),
            KEEP_UNLOCKED => (PAD, UNLOCK_TOP, WIDTH - 2 * PAD),
            SETTINGS_BUTTON => (PAD - 8, FOOTER_TOP, 84),
            SETUP_BUTTON => (PAD - 8 + 84 + 4, FOOTER_TOP, 166),
            _ => (WIDTH - PAD + 8 - 70, FOOTER_TOP, 70),
        };
        let (left, top) = (self.u(left), self.u(top));
        RECT { left, top, right: left + self.u(width), bottom: top + self.u(BUTTON_SIZE) }
    }

    fn button_name(&self, id: u16) -> String {
        match id {
            COPY if self.is_copied.get() => text("tray_panel.copied", &[]),
            COPY => text("tray_panel.copy", &[]),
            QR => text("tray.show_qr", &[]),
            PAIR => text("tray.pair_with_code", &[]),
            KEEP_UNLOCKED => text("settings.keep_unlocked", &[]),
            SETTINGS_BUTTON => text("tray.settings", &[]),
            SETUP_BUTTON => text("tray.setup_guide", &[]),
            _ => text("tray_panel.quit", &[]),
        }
    }

    fn build(&self) -> Result<()> {
        let instance = unsafe { GetModuleHandleW(None)? };
        for id in BUTTONS {
            let frame = self.button_frame(id);
            let button = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("BUTTON"),
                    &HSTRING::from(self.button_name(id)),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(if id == KEEP_UNLOCKED { BS_AUTOCHECKBOX as u32 } else { BS_OWNERDRAW as u32 }),
                    frame.left,
                    frame.top,
                    frame.right - frame.left,
                    frame.bottom - frame.top,
                    Some(self.window),
                    Some(HMENU(id as usize as *mut _)),
                    Some(instance.into()),
                    None,
                )?
            };
            // Hovering is not reported to owner-drawn buttons; the subclass tells the panel.
            let _ = unsafe { SetWindowSubclass(button, Some(hover_procedure), id as usize, 0) };
            if id == KEEP_UNLOCKED {
                unsafe {
                    SendMessageW(button, WM_SETFONT, Some(WPARAM(self.fonts.body.0 as usize)), Some(LPARAM(1)));
                    let _ = SetWindowTheme(button, if self.theme.dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, PCWSTR::null());
                }
            }
        }
        self.sync_keep_unlocked();
        Ok(())
    }

    fn sync_keep_unlocked(&self) {
        let checked = self.server.settings.read().unwrap().keeps_screen_unlocked;
        if let Ok(button) = unsafe { GetDlgItem(Some(self.window), i32::from(KEEP_UNLOCKED)) } {
            unsafe { SendMessageW(button, BM_SETCHECK, Some(WPARAM(usize::from(checked))), None) };
        }
    }

    fn refresh_snapshot(&self) {
        let latest = Snapshot::read(&self.server);
        if *self.snapshot.borrow() != latest {
            *self.snapshot.borrow_mut() = latest;
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
            }
        }
        self.sync_keep_unlocked();
    }

    fn refresh(&self) {
        self.refresh_snapshot();
        // The panel closes when it loses the focus; this catches a focus change that never reached it.
        if unsafe { GetForegroundWindow() } != self.window {
            unsafe {
                let _ = DestroyWindow(self.window);
            }
        }
    }

    fn set_copied(&self, is_copied: bool) {
        self.is_copied.set(is_copied);
        if let Ok(button) = unsafe { GetDlgItem(Some(self.window), i32::from(COPY)) } {
            unsafe {
                let _ = SetWindowTextW(button, &HSTRING::from(self.button_name(COPY)));
                let _ = InvalidateRect(Some(button), None, false);
            }
        }
        unsafe {
            if is_copied {
                SetTimer(Some(self.window), COPIED_TIMER, 1500, None);
            } else {
                let _ = KillTimer(Some(self.window), COPIED_TIMER);
            }
        }
    }

    fn set_hovered(&self, id: u16) {
        let previous = self.hovered.replace(id);
        for changed in [previous, id] {
            if changed != 0
                && let Ok(button) = unsafe { GetDlgItem(Some(self.window), i32::from(changed)) }
            {
                unsafe {
                    let _ = InvalidateRect(Some(button), None, false);
                }
            }
        }
    }

    fn command(&self, id: u16) {
        match id {
            COPY => {
                let code = self.snapshot.borrow().code.clone();
                match tray::copy_text(self.window, &code) {
                    Ok(()) => self.set_copied(true),
                    Err(error) => self.fail("settings.copy_failed", error.to_string()),
                }
            }
            QR => {
                // The QR code opens under this button, so remember where it is before the panel is gone.
                if let Ok(button) = unsafe { GetDlgItem(Some(self.window), i32::from(QR)) } {
                    pairing_qr::set_anchor(button);
                }
                self.close_and_post(SHOW_QR);
            }
            PAIR => {
                // The six digits open under this button, as the QR code does.
                if let Ok(button) = unsafe { GetDlgItem(Some(self.window), i32::from(PAIR)) } {
                    pairing_short_code::set_anchor(button);
                }
                self.close_and_post(PAIR_WITH_CODE);
            }
            SETTINGS_BUTTON => self.close_and_post(SETTINGS),
            SETUP_BUTTON => self.close_and_post(SETUP_GUIDE),
            QUIT_BUTTON => self.close_and_post(QUIT),
            KEEP_UNLOCKED => {
                let checked = unsafe { GetDlgItem(Some(self.window), i32::from(KEEP_UNLOCKED)) }.ok()
                    .is_some_and(|button| unsafe { SendMessageW(button, BM_GETCHECK, None, None) }.0 == 1);
                match self.server.set_keeps_screen_unlocked(checked) {
                    Ok(()) => {
                        self.refresh_snapshot();
                        super::settings_window::refresh_keep_unlocked();
                    }
                    Err(error) => {
                        self.sync_keep_unlocked();
                        self.fail("settings.save_failed", error.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    /// Closes the panel (it would close anyway once the box takes the focus) and tells the tray what to do.
    fn close_and_post(&self, command: usize) {
        let (tray, window) = (self.tray, self.window);
        unsafe {
            let _ = DestroyWindow(window);
            if !tray.0.is_null() {
                let _ = PostMessageW(Some(tray), WM_COMMAND, WPARAM(command), LPARAM(0));
            }
        }
    }

    fn fail(&self, key: &str, detail: String) {
        let (tray, window) = (self.tray, self.window);
        unsafe {
            let _ = DestroyWindow(window);
        }
        show_error(tray, key, &detail);
    }

    // --- drawing ---

    fn paint(&self) {
        let mut paint = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(self.window, &mut paint) };
        let mut frame = RECT::default();
        unsafe {
            let _ = GetClientRect(self.window, &mut frame);
            // Back buffer: the buttons are separate windows, so there is nothing to flicker, but the panel is also
            // redrawn on every change of the numbers.
            let buffer = CreateCompatibleDC(Some(dc));
            let bitmap = CreateCompatibleBitmap(dc, frame.right, frame.bottom);
            let old = SelectObject(buffer, bitmap.into());
            self.draw(buffer, &frame);
            let _ = BitBlt(dc, 0, 0, frame.right, frame.bottom, Some(buffer), 0, 0, SRCCOPY);
            SelectObject(buffer, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(buffer);
            let _ = EndPaint(self.window, &paint);
        }
    }

    fn draw(&self, dc: HDC, frame: &RECT) {
        let theme = &self.theme;
        let snapshot = self.snapshot.borrow();
        unsafe {
            FillRect(dc, frame, theme.background_brush);
            SetBkMode(dc, TRANSPARENT);
            let _ = DrawIconEx(dc, self.u(PAD), self.u(PAD), self.icon, self.u(ICON), self.u(ICON), 0, None, DI_NORMAL);
        }
        // Header: the name, the number of clients at the right, the state below.
        let right = self.u(WIDTH - PAD);
        let clients = text("tray_panel.connected", &[("count", snapshot.clients.to_string())]);
        let clients_width = self.measure(dc, self.fonts.caption, &clients);
        let mut clients_frame = RECT {
            left: right - clients_width,
            top: self.u(NAME_TOP),
            right,
            bottom: self.u(NAME_TOP + NAME_HEIGHT),
        };
        self.text(dc, self.fonts.caption, theme.text, &clients, &mut clients_frame, DT_RIGHT);
        let mut name_frame = RECT {
            left: self.u(TEXT_X),
            top: self.u(NAME_TOP),
            right: clients_frame.left - self.u(8),
            bottom: self.u(NAME_TOP + NAME_HEIGHT),
        };
        self.text(dc, self.fonts.name, theme.text, &snapshot.name, &mut name_frame, DT_END_ELLIPSIS);
        let dot = self.u(8);
        let dot_top = self.u(STATUS_TOP + STATUS_HEIGHT / 2) - dot / 2;
        unsafe {
            // Green while listening, the warning colour (`DeskMeltTheme.warning`) when the port could not be used.
            let brush = CreateSolidBrush(if snapshot.listen_error.is_some() { rgb(229, 142, 0) } else { rgb(76, 175, 112) });
            let old_brush = SelectObject(dc, brush.into());
            let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
            let _ = Ellipse(dc, self.u(TEXT_X), dot_top, self.u(TEXT_X) + dot, dot_top + dot);
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            let _ = DeleteObject(brush.into());
        }
        let status = match &snapshot.listen_error {
            Some(reason) => text("tray_panel.not_listening", &[("reason", reason.clone())]),
            None => text("tray_panel.listening", &[("port", snapshot.port.to_string())]),
        };
        let mut status_frame = RECT {
            left: self.u(TEXT_X) + dot + self.u(8),
            top: self.u(STATUS_TOP),
            right,
            bottom: self.u(STATUS_TOP + STATUS_HEIGHT),
        };
        self.text(dc, self.fonts.body, theme.muted, &status, &mut status_frame, DT_END_ELLIPSIS);

        // The pairing code card.
        let mut label_frame = RECT {
            left: self.u(PAD),
            top: self.u(LABEL_TOP),
            right,
            bottom: self.u(LABEL_TOP + LABEL_HEIGHT),
        };
        self.text(dc, self.fonts.caption, theme.muted, &text("tray_panel.pairing_code", &[]), &mut label_frame, DT_LEFT);
        unsafe {
            let pen = CreatePen(PS_SOLID, 1, theme.border);
            let old_pen = SelectObject(dc, pen.into());
            let old_brush = SelectObject(dc, theme.card_brush.into());
            let radius = self.u(16);
            let _ = RoundRect(dc, self.u(PAD), self.u(CARD_TOP), right, self.u(CARD_BOTTOM), radius, radius);
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            let _ = DeleteObject(pen.into());
        }
        let mut code_frame = RECT {
            left: self.u(PAD + 12),
            top: self.u(CARD_TOP),
            right: self.button_frame(COPY).left - self.u(8),
            bottom: self.u(CARD_BOTTOM),
        };
        self.text(dc, self.fonts.code, theme.text, &snapshot.code, &mut code_frame, DT_LEFT);
        unsafe {
            let line = RECT {
                left: self.u(PAD),
                top: self.u(DIVIDER),
                right,
                bottom: self.u(DIVIDER) + 1.max(self.u(1)),
            };
            let brush = CreateSolidBrush(theme.border);
            FillRect(dc, &line, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    fn measure(&self, dc: HDC, font: HFONT, value: &str) -> i32 {
        let mut units: Vec<u16> = value.encode_utf16().collect();
        let mut frame = RECT::default();
        unsafe {
            let old = SelectObject(dc, font.into());
            DrawTextW(dc, &mut units, &mut frame, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(dc, old);
        }
        frame.right - frame.left
    }

    /// One line of text, vertically centered in `frame`.
    fn text(&self, dc: HDC, font: HFONT, color: COLORREF, value: &str, frame: &mut RECT, align: DRAW_TEXT_FORMAT) {
        let mut units: Vec<u16> = value.encode_utf16().collect();
        unsafe {
            let old = SelectObject(dc, font.into());
            SetTextColor(dc, color);
            DrawTextW(dc, &mut units, frame, align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
            SelectObject(dc, old);
        }
    }

    fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let id = item.CtlID as u16;
        let theme = &self.theme;
        let dc = item.hDC;
        let frame = item.rcItem;
        let is_pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
        let is_highlighted = is_pressed || self.hovered.get() == id;
        let is_icon = id == COPY || id == QR || id == PAIR;
        unsafe {
            // Under the button: the card for the icon buttons, the panel for the footer.
            FillRect(dc, &frame, if is_icon { theme.card_brush } else { theme.background_brush });
            SetBkMode(dc, TRANSPARENT);
            if is_highlighted {
                let brush = CreateSolidBrush(theme.selection);
                let old_brush = SelectObject(dc, brush.into());
                let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
                let radius = self.u(12);
                let _ = RoundRect(dc, frame.left, frame.top, frame.right + 1, frame.bottom + 1, radius, radius);
                SelectObject(dc, old_pen);
                SelectObject(dc, old_brush);
                let _ = DeleteObject(brush.into());
            }
        }
        let mut area = frame;
        if is_icon {
            let glyph = match id {
                COPY if self.is_copied.get() => "\u{e73e}",
                COPY => "\u{e8c8}",
                // Dialpad.
                PAIR => "\u{e75f}",
                _ => "\u{ed14}",
            };
            self.text(dc, self.fonts.glyphs, theme.text, glyph, &mut area, DT_CENTER);
        } else if id == SETTINGS_BUTTON || id == SETUP_BUTTON {
            area.left += self.u(8);
            self.text(dc, self.fonts.body, theme.muted_or_text(is_highlighted), &self.button_name(id), &mut area, DT_LEFT);
        } else {
            area.right -= self.u(8);
            self.text(dc, self.fonts.body, theme.muted_or_text(is_highlighted), &self.button_name(id), &mut area, DT_RIGHT);
        }
        if item.itemState.0 & ODS_FOCUS.0 != 0 && item.itemState.0 & ODS_NOFOCUSRECT.0 == 0 {
            let mut focus = frame;
            unsafe {
                let _ = InflateRect(&mut focus, -self.u(2), -self.u(2));
                let _ = DrawFocusRect(dc, &focus);
            }
        }
    }
}

impl Theme {
    /// The footer's text is quieter until the pointer is over it.
    fn muted_or_text(&self, is_highlighted: bool) -> COLORREF {
        if is_highlighted { self.text } else { self.muted }
    }
}

/// Tells the panel which button the pointer is over.
unsafe extern "system" fn hover_procedure(
    button: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    let panel = unsafe { GetParent(button) }.ok().and_then(state);
    match message {
        WM_MOUSEMOVE => {
            if let Some(panel) = panel
                && panel.hovered.get() != id as u16
            {
                panel.set_hovered(id as u16);
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: button,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut track) };
            }
        }
        WM_MOUSELEAVE => {
            if let Some(panel) = panel
                && panel.hovered.get() == id as u16
            {
                panel.set_hovered(0);
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(button, message, wp, lp) }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_NCDESTROY {
        let pointer = unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, 0) } as *mut State;
        if !pointer.is_null() {
            drop(unsafe { Box::from_raw(pointer) });
        }
        WINDOW.set(None);
        CLOSED_AT.set(Some(Instant::now()));
        return unsafe { DefWindowProcW(window, message, wp, lp) };
    }
    let Some(panel) = state(window) else { return unsafe { DefWindowProcW(window, message, wp, lp) } };
    match message {
        WM_PAINT => {
            panel.paint();
            LRESULT(0)
        }
        WM_PRINTCLIENT => {
            // A preview harness asks the window to draw itself into its own DC.
            let mut frame = RECT::default();
            unsafe {
                let _ = GetClientRect(window, &mut frame);
            }
            panel.draw(HDC(wp.0 as *mut _), &frame);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let dc = HDC(wp.0 as *mut _);
            unsafe {
                SetTextColor(dc, panel.theme.text);
                SetBkColor(dc, panel.theme.background);
                LRESULT(panel.theme.background_brush.0 as isize)
            }
        }
        WM_DRAWITEM => {
            if let Some(item) = unsafe { (lp.0 as *const DRAWITEMSTRUCT).as_ref() } {
                panel.draw_button(item);
            }
            LRESULT(1)
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as u16;
            let notification = (wp.0 >> 16) as u32;
            if BUTTONS.contains(&id) && notification == BN_CLICKED {
                panel.command(id);
            } else if id == IDOK.0 as u16 {
                // Enter on the focused button (the dialog manager sends IDOK for it).
                let focus = unsafe { GetFocus() };
                if let Ok(id) = u16::try_from(unsafe { GetDlgCtrlID(focus) })
                    && BUTTONS.contains(&id)
                {
                    if id == KEEP_UNLOCKED {
                        unsafe { SendMessageW(focus, BM_CLICK, None, None) };
                    } else {
                        panel.command(id);
                    }
                }
            } else if id == IDCANCEL.0 as u16 {
                unsafe {
                    let _ = DestroyWindow(window);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                REFRESH_TIMER => panel.refresh(),
                COPIED_TIMER => panel.set_copied(false),
                _ => {}
            }
            LRESULT(0)
        }
        WM_ACTIVATE if (wp.0 & 0xffff) as u32 == WA_INACTIVE => {
            unsafe {
                let _ = DestroyWindow(window);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wp, lp) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_panel_checkbox_persists_and_refreshes_without_starting_a_power_worker() {
        let server = crate::server::integration_tests::test_server();
        open_with_visibility(server.clone(), HWND::default(), Area { left: 0, top: 0, right: 16, bottom: 16 }, false).unwrap();
        let window = WINDOW.get().unwrap();
        let button = unsafe { GetDlgItem(Some(window), i32::from(KEEP_UNLOCKED)) }.unwrap();
        assert!(!unsafe { IsWindowVisible(window) }.as_bool());
        assert_eq!((unsafe { GetWindowLongW(button, GWL_STYLE) } as u32) & 0xf, BS_AUTOCHECKBOX as u32);
        assert_eq!(unsafe { SendMessageW(button, BM_GETCHECK, None, None) }.0, 0);
        unsafe {
            SendMessageW(button, BM_SETCHECK, Some(WPARAM(1)), None);
            SendMessageW(window, WM_COMMAND, Some(WPARAM(((BN_CLICKED as usize) << 16) | KEEP_UNLOCKED as usize)), Some(LPARAM(button.0 as isize)));
        }
        assert!(server.settings.read().unwrap().keeps_screen_unlocked);
        assert!(crate::config::Settings::load_or_create(&server.settings_path).unwrap().keeps_screen_unlocked);
        server.set_keeps_screen_unlocked(false).unwrap();
        state(window).unwrap().refresh_snapshot();
        assert_eq!(unsafe { SendMessageW(button, BM_GETCHECK, None, None) }.0, 0);
        let _ = unsafe { DestroyWindow(window) };
        assert!(WINDOW.get().is_none());
        std::fs::remove_file(&server.settings_path).unwrap();
    }
}
