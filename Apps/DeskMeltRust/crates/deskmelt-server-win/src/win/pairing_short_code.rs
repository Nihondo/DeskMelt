//! "Pair with Code" (the Mac server's `OneTimePairingView`, G-94): a small modeless window that shows six digits a client
//! can enter instead of the pairing code. The code lives in `Server::one_time_code` only while this window is open; it
//! changes every minute (`WM_TIMER`), closes two seconds after a client used it, after five minutes, or when the pairing
//! code is replaced. Placed like the QR code window (`pairing_qr::set_anchor`, `place_popover`) and kept on top, so
//! it stays while the code is typed on the other device. All HWNDs belong to the tray's UI thread.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, ODS_SELECTED};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use dm_core::one_time_pairing_code::LIFETIME;

use super::settings_window::{Theme, scale};
use crate::localization::text;
use crate::panel_layout::{Area, place_popover};
use crate::server::Server;

const WIDTH: i32 = 320;
const MARGIN: i32 = 20;
const INSTRUCTION_TOP: i32 = MARGIN;
const INSTRUCTION_HEIGHT: i32 = 40;
const DIGITS_TOP: i32 = INSTRUCTION_TOP + INSTRUCTION_HEIGHT + 4;
const DIGITS_HEIGHT: i32 = 60;
const BAR_TOP: i32 = DIGITS_TOP + DIGITS_HEIGHT + 8;
const BAR_HEIGHT: i32 = 6;
const REMAINING_TOP: i32 = BAR_TOP + BAR_HEIGHT + 6;
const REMAINING_HEIGHT: i32 = 20;
const BUTTON_TOP: i32 = REMAINING_TOP + REMAINING_HEIGHT + 12;
const BUTTON_WIDTH: i32 = 180;
const BUTTON_HEIGHT: i32 = 32;
const HEIGHT: i32 = BUTTON_TOP + BUTTON_HEIGHT + MARGIN;
/// Space between the button and the window, in 96-dpi units.
const ANCHOR_GAP: i32 = 8;

const NEW_CODE: u16 = 101;
const TICK_TIMER: usize = 1;
const CLOSE_TIMER: usize = 2;
const TICK_MS: u32 = 250;
/// "Paired with …" stays this long before the window closes.
const PAIRED_MS: u32 = 2_000;

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
    /// The button the next `open` belongs to (set by whoever has the button, since the tray panel is gone by then).
    static ANCHOR: Cell<Option<Area>> = const { Cell::new(None) };
}

#[derive(Clone, PartialEq)]
enum Phase {
    Showing { code: String, remaining: u32 },
    Locked,
    Paired(String),
}

struct Fonts {
    body: HFONT,
    digits: HFONT,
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
            body: font(w!("Segoe UI"), 14, FW_NORMAL.0 as i32),
            digits: font(w!("Cascadia Mono"), 44, FW_SEMIBOLD.0 as i32),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for font in [self.body, self.digits] {
                let _ = DeleteObject(font.into());
            }
        }
    }
}

struct State {
    server: Arc<Server>,
    window: HWND,
    button: Cell<HWND>,
    dpi: Cell<u32>,
    phase: RefCell<Phase>,
    theme: RefCell<Theme>,
    fonts: RefCell<Fonts>,
}

/// Remembers `button` (a window of this process) so that the next `open` puts the window under it.
pub fn set_anchor(button: HWND) {
    let mut frame = RECT::default();
    if !button.0.is_null() && unsafe { GetWindowRect(button, &mut frame) }.is_ok() {
        set_anchor_rect(frame);
    }
}

/// Remembers a screen-coordinate rectangle so the next `open` puts the window next to it.
pub fn set_anchor_rect(frame: RECT) {
    ANCHOR.set(Some(Area { left: frame.left, top: frame.top, right: frame.right, bottom: frame.bottom }));
}

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);

fn window_size(dpi: u32) -> (i32, i32) {
    let mut frame = RECT { left: 0, top: 0, right: scale(WIDTH, dpi), bottom: scale(HEIGHT, dpi) };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut frame, STYLE, false, WS_EX_TOPMOST, dpi);
    }
    (frame.right - frame.left, frame.bottom - frame.top)
}

/// The top-left corner and the DPI for the window next to `anchor`.
fn anchored(anchor: Area) -> (i32, i32, u32) {
    let center = POINT { x: anchor.center_x(), y: anchor.center_y() };
    let monitor = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    let work = Area { left: info.rcWork.left, top: info.rcWork.top, right: info.rcWork.right, bottom: info.rcWork.bottom };
    let (mut dpi_x, mut dpi_y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let dpi = dpi_x.max(96);
    let (width, height) = window_size(dpi);
    let (x, y) = place_popover(anchor, width, height, work, scale(ANCHOR_GAP, dpi));
    (x, y, dpi)
}

/// Shows the window with a new code, or brings the open one to the front (its code stays).
pub fn open(server: Arc<Server>) -> Result<()> {
    let anchor = ANCHOR.take();
    if let Some(window) = WINDOW.get() {
        unsafe {
            let _ = ShowWindow(window, SW_RESTORE);
            let _ = SetForegroundWindow(window);
        }
        return Ok(());
    }
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        lpszClassName: w!("DeskMeltPairWithCode"),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let (left, top, dpi) = match anchor {
        Some(anchor) => anchored(anchor),
        None => (CW_USEDEFAULT, CW_USEDEFAULT, unsafe { GetDpiForSystem() }.max(96)),
    };
    let (width, height) = window_size(dpi);
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            w!("DeskMeltPairWithCode"),
            &HSTRING::from(text("pair_code.title", &[])),
            STYLE,
            left,
            top,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )?
    };
    super::tray::set_window_icons(window);
    server.one_time_code.open();
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    let state = Box::new(State {
        server,
        window,
        button: Cell::new(HWND::default()),
        dpi: Cell::new(dpi),
        phase: RefCell::new(Phase::Locked),
        theme: RefCell::new(Theme::new()),
        fonts: RefCell::new(Fonts::new(dpi)),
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
        let _ = SetTimer(Some(window), TICK_TIMER, TICK_MS, None);
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
    }
    Ok(())
}

/// Closes the window from the message loop: never destroy it while a `&State` is in use, since `WM_NCDESTROY` frees the
/// state at once (review 88e8c73..c31532d, agy R2).
fn close_later(window: HWND) {
    unsafe {
        let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// For the tray's message loop: Esc closes the window also while its button has the focus (the key goes to the button).
pub fn translate_message(message: &MSG) -> bool {
    let Some(window) = WINDOW.get() else { return false };
    let is_ours = message.hwnd == window || unsafe { IsChild(window, message.hwnd) }.as_bool();
    if is_ours && message.message == WM_KEYDOWN && message.wParam.0 == usize::from(VK_ESCAPE.0) {
        close_later(window);
        return true;
    }
    false
}

fn state<'a>(window: HWND) -> Option<&'a State> {
    let pointer = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const State;
    unsafe { pointer.as_ref() }
}

impl State {
    fn u(&self, value: i32) -> i32 {
        scale(value, self.dpi.get())
    }

    fn build(&self) -> Result<()> {
        let button = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                &HSTRING::from(text("pair_code.show_new", &[])),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                0,
                0,
                0,
                0,
                Some(self.window),
                Some(HMENU(usize::from(NEW_CODE) as *mut _)),
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        self.button.set(button);
        dm_win::theme::set_dark_title_bar(self.window, self.theme.borrow().dark);
        self.layout();
        self.tick();
        Ok(())
    }

    fn layout(&self) {
        let left = (self.u(WIDTH) - self.u(BUTTON_WIDTH)) / 2;
        unsafe {
            let _ = MoveWindow(self.button.get(), left, self.u(BUTTON_TOP), self.u(BUTTON_WIDTH), self.u(BUTTON_HEIGHT), true);
        }
    }

    /// Renews the code when its minute is over and draws what changed; closes the window when the code is gone.
    fn tick(&self) {
        if matches!(*self.phase.borrow(), Phase::Paired(_)) {
            return;
        }
        let slot = &self.server.one_time_code;
        let Some(shown) = slot.current() else {
            close_later(self.window);
            return;
        };
        let now = slot.now();
        let phase = if let Some(device) = shown.paired_device {
            unsafe {
                let _ = SetTimer(Some(self.window), CLOSE_TIMER, PAIRED_MS, None);
                let _ = ShowWindow(self.button.get(), SW_HIDE);
            }
            Phase::Paired(device)
        } else if shown.code.is_open_too_long(now) {
            close_later(self.window);
            return;
        } else if shown.code.is_locked() {
            Phase::Locked
        } else {
            Phase::Showing { code: shown.code.code().to_owned(), remaining: shown.code.remaining(now).ceil() as u32 }
        };
        if *self.phase.borrow() != phase {
            *self.phase.borrow_mut() = phase;
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
            }
        }
    }

    fn new_code(&self) {
        self.server.one_time_code.open();
        self.tick();
    }

    fn text(&self, dc: HDC, font: HFONT, color: COLORREF, value: &str, frame: &mut RECT, format: DRAW_TEXT_FORMAT) {
        let mut units: Vec<u16> = value.encode_utf16().collect();
        unsafe {
            let old = SelectObject(dc, font.into());
            SetTextColor(dc, color);
            DrawTextW(dc, &mut units, frame, format | DT_NOPREFIX);
            SelectObject(dc, old);
        }
    }

    fn paint(&self) {
        let mut paint = PAINTSTRUCT::default();
        let dc = unsafe { BeginPaint(self.window, &mut paint) };
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.window, &mut client);
        }
        // Drawn into a buffer first, so the digits do not flicker every second.
        unsafe {
            let buffer = CreateCompatibleDC(Some(dc));
            let bitmap = CreateCompatibleBitmap(dc, client.right, client.bottom);
            let old = SelectObject(buffer, bitmap.into());
            self.draw(buffer, &client);
            let _ = BitBlt(dc, 0, 0, client.right, client.bottom, Some(buffer), 0, 0, SRCCOPY);
            SelectObject(buffer, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(buffer);
            let _ = EndPaint(self.window, &paint);
        }
    }

    fn draw(&self, dc: HDC, client: &RECT) {
        let theme = self.theme.borrow();
        let fonts = self.fonts.borrow();
        unsafe {
            let _ = FillRect(dc, client, theme.background_brush);
            SetBkMode(dc, TRANSPARENT);
        }
        let row = |top: i32, height: i32| RECT {
            left: self.u(MARGIN),
            top: self.u(top),
            right: self.u(WIDTH - MARGIN),
            bottom: self.u(top + height),
        };
        let centered = DT_CENTER | DT_SINGLELINE | DT_VCENTER;
        match &*self.phase.borrow() {
            Phase::Showing { code, remaining } => {
                let mut instruction = row(INSTRUCTION_TOP, INSTRUCTION_HEIGHT);
                self.text(dc, fonts.body, theme.text, &text("pair_code.instruction", &[]), &mut instruction, DT_CENTER | DT_WORDBREAK);
                let mut digits = row(DIGITS_TOP, DIGITS_HEIGHT);
                self.text(dc, fonts.digits, theme.text, &spaced(code), &mut digits, centered);
                let bar = row(BAR_TOP, BAR_HEIGHT);
                let filled = (f64::from(bar.right - bar.left) * f64::from(*remaining) / LIFETIME).round() as i32;
                unsafe {
                    let track = CreateSolidBrush(theme.border);
                    let _ = FillRect(dc, &bar, track);
                    let _ = DeleteObject(track.into());
                    let brand = CreateSolidBrush(theme.brand);
                    let _ = FillRect(dc, &RECT { right: bar.left + filled.clamp(0, bar.right - bar.left), ..bar }, brand);
                    let _ = DeleteObject(brand.into());
                }
                let mut seconds = row(REMAINING_TOP, REMAINING_HEIGHT);
                let label = text("pair_code.new_code_in", &[("seconds", remaining.to_string())]);
                self.text(dc, fonts.body, theme.muted, &label, &mut seconds, centered);
            }
            Phase::Locked => {
                let mut message = row(DIGITS_TOP, DIGITS_HEIGHT);
                self.text(dc, fonts.body, theme.text, &text("pair_code.locked", &[]), &mut message, centered);
            }
            Phase::Paired(device) => {
                let mut message = row(DIGITS_TOP, DIGITS_HEIGHT);
                let label = text("pair_code.paired", &[("device", device.clone())]);
                self.text(dc, fonts.body, theme.text, &label, &mut message, DT_CENTER | DT_WORDBREAK);
            }
        }
    }

    fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let theme = self.theme.borrow();
        let dc = item.hDC;
        let frame = item.rcItem;
        let is_pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
        unsafe {
            let _ = FillRect(dc, &frame, theme.background_brush);
            SetBkMode(dc, TRANSPARENT);
            let brush = CreateSolidBrush(if is_pressed { theme.selection } else { theme.card });
            let pen = CreatePen(PS_SOLID, 1, theme.border);
            let old_brush = SelectObject(dc, brush.into());
            let old_pen = SelectObject(dc, pen.into());
            let radius = self.u(12);
            let _ = RoundRect(dc, frame.left, frame.top, frame.right, frame.bottom, radius, radius);
            SelectObject(dc, old_pen);
            SelectObject(dc, old_brush);
            let _ = DeleteObject(brush.into());
            let _ = DeleteObject(pen.into());
        }
        let mut area = frame;
        let fonts = self.fonts.borrow();
        self.text(dc, fonts.body, theme.text, &text("pair_code.show_new", &[]), &mut area, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        if item.itemState.0 & ODS_FOCUS.0 != 0 && item.itemState.0 & ODS_NOFOCUSRECT.0 == 0 {
            let mut focus = frame;
            unsafe {
                let _ = InflateRect(&mut focus, -self.u(3), -self.u(3));
                let _ = DrawFocusRect(dc, &focus);
            }
        }
    }
}

/// "123 456": easier to read out and to type.
fn spaced(code: &str) -> String {
    if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code.to_owned() }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_NCDESTROY {
        let pointer = unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, 0) } as *mut State;
        if !pointer.is_null() {
            // Closing the window takes the code away: a code shown no more passes no more.
            let state = unsafe { Box::from_raw(pointer) };
            state.server.one_time_code.close();
        }
        if WINDOW.get() == Some(window) {
            WINDOW.set(None);
        }
        return unsafe { DefWindowProcW(window, message, wp, lp) };
    }
    if message == WM_CLOSE {
        // Destroyed here, with no `&State` alive.
        unsafe {
            let _ = DestroyWindow(window);
        }
        return LRESULT(0);
    }
    let Some(state) = state(window) else { return unsafe { DefWindowProcW(window, message, wp, lp) } };
    match message {
        WM_PAINT => {
            state.paint();
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_TIMER if wp.0 == TICK_TIMER => {
            state.tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == CLOSE_TIMER => {
            close_later(window);
            LRESULT(0)
        }
        WM_COMMAND if (wp.0 & 0xffff) as u16 == NEW_CODE && ((wp.0 >> 16) & 0xffff) as u32 == BN_CLICKED => {
            state.new_code();
            LRESULT(0)
        }
        WM_DRAWITEM => {
            let item = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            state.draw_button(item);
            LRESULT(1)
        }
        WM_KEYDOWN if wp.0 == usize::from(VK_ESCAPE.0) => {
            close_later(window);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            state.dpi.set((wp.0 & 0xffff) as u32);
            super::tray::set_window_icons(window);
            *state.fonts.borrow_mut() = Fonts::new(state.dpi.get());
            let frame = unsafe { &*(lp.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(
                    window,
                    None,
                    frame.left,
                    frame.top,
                    frame.right - frame.left,
                    frame.bottom - frame.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            state.layout();
            LRESULT(0)
        }
        WM_THEMECHANGED | WM_SETTINGCHANGE => {
            *state.theme.borrow_mut() = Theme::new();
            dm_win::theme::set_dark_title_bar(window, state.theme.borrow().dark);
            unsafe {
                let _ = InvalidateRect(Some(window), None, true);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wp, lp) },
    }
}
